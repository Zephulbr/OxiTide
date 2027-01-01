import { SvelteMap } from "svelte/reactivity";
import { api, type TrackFlag } from "./api";
import { tidalDtoRef, tidalId, tidalRef, type TrackRef } from "./refs";

/// What a play looks up first: the song it starts with and the ones after it
/// that fit the same TIDAL request (`TRACK_FLAGS_BATCH` in track_flags.rs).
const START_WINDOW = 20;
/// The longest a play waits for that lookup (`START_CHECK` in track_flags.rs).
const START_CHECK_MS = 1000;

export interface TrackFlagInfo {
  explicit: boolean | null;
  ai: boolean | null;
  /// True once a lookup for this ref has completed, even if the API returned
  /// no attributes; prevents re-requesting permanently unknown refs.
  fetched: boolean;
}

/// Anything the flags store can key: a shared-surface row carries its ref (a
/// queue item as `track_id`, a track row as `track`), a TIDAL catalogue DTO its
/// numeric id. `get_track_flags` is TIDAL-only, so only the TIDAL half is ever
/// looked up; a ref from another source stays unknown (fail open).
export type TrackLike =
  | { track: TrackRef; explicit?: boolean }
  | { track_id: TrackRef; explicit?: boolean }
  | { id: number; explicit?: boolean };

/// The ref a track-like carries, or null for a TIDAL DTO whose id cannot be
/// one (never in practice; kept total for the compiler).
export function trackRefOf(track: TrackLike): TrackRef | null {
  if ("track" in track) return track.track;
  if ("track_id" in track) return track.track_id;
  return tidalRef(track.id);
}

export interface Playable<T> {
  items: T[];
  start: number;
}

export interface TrackFlagsStore {
  readonly blockExplicit: boolean;
  readonly blockAi: boolean;
  readonly showLabels: boolean;
  init(): Promise<void>;
  setContentFlags(blockExplicit: boolean, blockAi: boolean): void;
  setShowLabels(show: boolean): void;
  recordTracks(tracks: readonly TrackLike[]): void;
  ensure(refs: readonly TrackRef[]): Promise<void>;
  isBlocked(track: TrackLike): boolean;
  blockReasons(track: TrackLike): ("explicit" | "ai")[];
  labels(track: TrackLike): ("explicit" | "ai")[];
  /// The tracks a play from `start` sends, or null when all are hidden. Waits
  /// only for the song it starts with: the app checks the rest of the queue
  /// while it plays (issue #136).
  filterPlayable<T extends TrackLike>(
    tracks: readonly T[],
    start: number,
  ): Promise<Playable<T> | null>;
  /// The tracks to add to a queue, none when all are hidden. Nothing waits to
  /// hear them, so every flag is looked up first.
  filterQueued<T extends TrackLike>(tracks: readonly T[]): Promise<T[]>;
  reset(): void;
}

/// Index of the original start track in the kept list, or of the next kept
/// track, clamped to the last kept item.
export function remapStart(ids: readonly number[], kept: readonly number[], start: number): number {
  if (kept.length === 0 || start >= ids.length) return 0;
  const exact = kept.indexOf(ids[start]);
  if (exact >= 0) return exact;
  const before = ids.slice(0, start).filter((id) => kept.includes(id)).length;
  return Math.min(before, kept.length - 1);
}

/// `remapStart` over ref identities: a mixed queue cannot use numeric ids.
function remapRefStart(ids: readonly (TrackRef | null)[], kept: readonly (TrackRef | null)[], start: number): number {
  if (kept.length === 0 || start >= ids.length) return 0;
  const target = ids[start];
  const exact = target === null ? -1 : kept.indexOf(target);
  if (exact >= 0) return exact;
  const before = ids.slice(0, start).filter((id) => id !== null && kept.includes(id)).length;
  return Math.min(before, kept.length - 1);
}

export function createTrackFlags(): TrackFlagsStore {
  let blockExplicit = $state(false);
  let blockAi = $state(false);
  let showLabels = $state(true);
  const flags = new SvelteMap<TrackRef, TrackFlagInfo>();
  const pending = new Set<TrackRef>();
  let flushing: Promise<void> | null = null;
  /// Settles once every play filtered so far has been sent.
  let playsSent: Promise<void> = Promise.resolve();

  function known(ref: TrackRef): boolean {
    return flags.get(ref)?.fetched === true;
  }

  async function init(): Promise<void> {
    try {
      const config = await api.getConfig();
      blockExplicit = config.content.block_explicit;
      blockAi = config.content.block_ai;
      showLabels = config.content.show_labels;
    } catch {
      // Defaults stay off; enforcement then matches a fresh config.
    }
  }

  function setContentFlags(explicit: boolean, ai: boolean) {
    blockExplicit = explicit;
    blockAi = ai;
  }

  function setShowLabels(show: boolean) {
    showLabels = show;
  }

  function recordTracks(tracks: readonly TrackLike[]) {
    for (const track of tracks) {
      if (track.explicit === undefined) continue;
      const ref = trackRefOf(track);
      if (ref === null) continue;
      const entry = flags.get(ref);
      if (entry?.explicit === track.explicit) continue;
      flags.set(ref, {
        explicit: track.explicit,
        ai: entry?.ai ?? null,
        fetched: entry?.fetched ?? false,
      });
    }
  }

  function merge(rows: readonly TrackFlag[]) {
    for (const row of rows) {
      const ref = tidalDtoRef(row.track_id);
      const entry = flags.get(ref);
      flags.set(ref, {
        explicit: row.explicit ?? entry?.explicit ?? null,
        ai: row.ai ?? entry?.ai ?? null,
        fetched: true,
      });
    }
  }

  /// The ids to ask TIDAL for: another source's track has no flags there.
  function tidalIds(refs: readonly TrackRef[]): number[] {
    return refs.map((ref) => tidalId(ref)).filter((id) => id !== null);
  }

  function refsOf(tracks: readonly TrackLike[]): TrackRef[] {
    return tracks.map((track) => trackRefOf(track)).filter((ref) => ref !== null);
  }

  async function ensure(refs: readonly TrackRef[]): Promise<void> {
    // Enrich for blocking or for tagging; labels-off and no filter is a no-op.
    if (!blockAi && !showLabels) return;
    for (const ref of refs) if (!known(ref)) pending.add(ref);
    if (pending.size === 0) {
      await flushing;
      return;
    }
    if (!flushing) {
      flushing = (async () => {
        // Let same-tick callers join this batch before it is snapshotted.
        await Promise.resolve();
        const batch = [...pending];
        pending.clear();
        try {
          const ids = tidalIds(batch);
          if (ids.length > 0) merge(await api.getTrackFlags(ids));
        } catch {
          // Fail open: unknown flags never block playback.
        } finally {
          flushing = null;
        }
      })();
    }
    await flushing;
    if (pending.size > 0) await ensure([]);
  }

  function blockReasons(track: TrackLike): ("explicit" | "ai")[] {
    const ref = trackRefOf(track);
    const entry = ref === null ? undefined : flags.get(ref);
    const reasons: ("explicit" | "ai")[] = [];
    if (blockExplicit && entry?.explicit === true) reasons.push("explicit");
    if (blockAi && entry?.ai === true) reasons.push("ai");
    return reasons;
  }

  function isBlocked(track: TrackLike): boolean {
    return blockReasons(track).length > 0;
  }

  /// Known flags for tagging, independent of the active filters. The DTO's
  /// explicit value covers rows before enrichment lands.
  function labels(track: TrackLike): ("explicit" | "ai")[] {
    const ref = trackRefOf(track);
    const entry = ref === null ? undefined : flags.get(ref);
    const explicit = entry?.explicit ?? track.explicit ?? null;
    const reasons: ("explicit" | "ai")[] = [];
    if (explicit === true) reasons.push("explicit");
    if (entry?.ai === true) reasons.push("ai");
    return reasons;
  }

  /// Its own request, not `ensure`'s: that one may be busy with a long list.
  async function checkStart(tracks: readonly TrackLike[], start: number): Promise<void> {
    const unknown = (list: readonly TrackLike[]) => tidalIds(refsOf(list).filter((ref) => !known(ref)));
    if (unknown(tracks.slice(start, start + 1)).length === 0) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const limit = new Promise<void>((resolve) => (timer = setTimeout(resolve, START_CHECK_MS)));
    const lookup = api
      .getTrackFlags(unknown(tracks.slice(start, start + START_WINDOW)))
      .then(merge)
      .catch(() => {
        // Fail open: unknown flags never block playback.
      });
    await Promise.race([lookup, limit]);
    clearTimeout(timer);
  }

  /// `checkStart`, letting plays through in the order they were clicked: a
  /// slower lookup must not send an older play after a newer one.
  async function checkInTurn(tracks: readonly TrackLike[], start: number): Promise<void> {
    const mine = Promise.all([playsSent, checkStart(tracks, start)]);
    // The next play waits a task longer, for this one's caller to send it.
    playsSent = mine.then(() => new Promise((resolve) => setTimeout(resolve)));
    await mine;
  }

  async function filterPlayable<T extends TrackLike>(
    tracks: readonly T[],
    start: number,
  ): Promise<Playable<T> | null> {
    recordTracks(tracks);
    if (blockAi) await checkInTurn(tracks, start);
    const items = tracks.filter((track) => !isBlocked(track));
    if (items.length === 0) return null;
    const kept = items.map((track) => trackRefOf(track));
    return { items, start: remapRefStart(tracks.map((track) => trackRefOf(track)), kept, start) };
  }

  async function filterQueued<T extends TrackLike>(tracks: readonly T[]): Promise<T[]> {
    recordTracks(tracks);
    if (blockAi) await ensure(refsOf(tracks));
    return tracks.filter((track) => !isBlocked(track));
  }

  // The toggles mirror global config, not account state, so they survive a
  // logout reset; only the per-account flag cache is dropped.
  function reset() {
    flags.clear();
    pending.clear();
    flushing = null;
  }

  return {
    get blockExplicit() {
      return blockExplicit;
    },
    get blockAi() {
      return blockAi;
    },
    get showLabels() {
      return showLabels;
    },
    init,
    setContentFlags,
    setShowLabels,
    recordTracks,
    ensure,
    isBlocked,
    blockReasons,
    labels,
    filterPlayable,
    filterQueued,
    reset,
  };
}

/// One app-wide instance; views and TrackTable consume it directly.
export const trackFlags = createTrackFlags();
