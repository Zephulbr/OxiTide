import { api, type AudioFormat, type OxitidePlaylist, type OxitidePlaylistEntry, type Quality, type QueueItem, type SourceState } from "./api";
import { refSource, type PlaylistRef, type TrackRef } from "./refs";
import type { TrackRow } from "./rows";

/// One playlist entry as a shared track row. The row comes from the entry's
/// snapshot (V2-D21), so it renders with its source off and never waits on one.
/// `available` is true until a source says otherwise (`availabilityOf`), which also
/// brings what the snapshot lacks for the quality badge: a file's format, a
/// stream's tier (UP-D3).
export interface EntryFacts {
  available: boolean;
  format?: AudioFormat;
  quality?: Quality;
}

export function entryRow(entry: OxitidePlaylistEntry, facts: EntryFacts = { available: true }): TrackRow {
  const item: QueueItem = entry.snapshot;
  return {
    track: entry.track,
    title: item.title,
    artist: item.artist,
    artists: item.artist_refs && item.artist_refs.length > 0 ? [...item.artist_refs] : undefined,
    album: item.album === "" ? undefined : item.album,
    album_ref: item.album_id ?? undefined,
    duration_secs: item.duration_secs,
    art: item.cover ?? undefined,
    added: new Date(entry.added_at).toISOString(),
    format: facts.format,
    quality: facts.quality,
    available: facts.available,
  };
}

/// Which of `refs` can play, by asking each source about its own refs. Only the
/// answers that came are returned: a source that cannot answer (signed out, needs
/// setup, not connected, or a failing call) leaves its rows as the snapshot says,
/// not as lost. `stateOf` is the source list's state for a key:
///   - `disabled`: its refs are unavailable, with no call;
///   - ready, offline or unknown to the list: asked (`get_track_summaries` leaves a
///     ref `null` when its source no longer lists the track, and a local track whose
///     drive is away answers `available: false`);
///   - any other state: not asked, so a signed-out TIDAL is never called for a page load.
/// One source failing never hides another's answers, since the command fails as a whole.
export async function availabilityOf(
  refs: readonly TrackRef[],
  stateOf: (source: string) => SourceState | undefined,
): Promise<Map<TrackRef, EntryFacts>> {
  const bySource = new Map<string, TrackRef[]>();
  for (const ref of new Set(refs)) {
    const group = bySource.get(refSource(ref));
    if (group === undefined) bySource.set(refSource(ref), [ref]);
    else group.push(ref);
  }
  const answers = new Map<TrackRef, EntryFacts>();
  await Promise.all(
    [...bySource].map(async ([source, group]) => {
      const state = stateOf(source);
      if (state === "disabled") {
        for (const ref of group) answers.set(ref, { available: false });
        return;
      }
      if (state !== undefined && state !== "ready" && state !== "offline") return;
      try {
        const found = await api.getTrackSummaries(group);
        group.forEach((ref, index) => {
          const summary = found[index] ?? null;
          answers.set(
            ref,
            summary === null
              ? { available: false }
              : { available: summary.available, format: summary.format, quality: summary.quality },
          );
        });
      } catch {
        // This source could not answer: its rows stay as the snapshot says.
      }
    }),
  );
  return answers;
}

/// One page of a playlist's entries, as the backend reads them: no source is asked,
/// so the rows are there as soon as the library answers.
export async function loadPlaylistItems(
  id: PlaylistRef,
  offset: number,
  limit: number,
): Promise<{ items: OxitidePlaylistEntry[]; total: number; playlist: OxitidePlaylist }> {
  const detail = await api.oxitidePlaylist(id, { offset, limit });
  return { items: detail.entries.items, total: detail.entries.total, playlist: detail.playlist };
}
/// Every entry of a playlist as rows, for a drop or a play that takes the whole list.
export async function loadPlaylistRows(id: PlaylistRef): Promise<TrackRow[]> {
  const rows: TrackRow[] = [];
  for (;;) {
    const detail = await api.oxitidePlaylist(id, { offset: rows.length, limit: 200 });
    for (const entry of detail.entries.items) rows.push(entryRow(entry));
    if (detail.entries.items.length === 0 || rows.length >= detail.entries.total) return rows;
  }
}

/// One step of a reorder: `oxitide_playlist_move(from, to)`, positions as the
/// playlist holds them right now.
export interface MoveStep {
  from: number;
  to: number;
}

/// The moves that put the rows at `from` (any order, positions as shown) just
/// before the row now at `slot` (0..total, the gap the pointer is over), keeping
/// their order among themselves. The backend moves one entry per call, so a
/// multi-row drag is a sequence: each step reads the playlist as the one before
/// left it. Rows above the slot go to `slot - 1` in order; rows below it go to
/// `slot`, `slot + 1`, … in order.
export function planMoves(total: number, from: readonly number[], slot: number): MoveStep[] {
  const rows = [...new Set(from)].filter((at) => at >= 0 && at < total).sort((a, b) => a - b);
  const steps: MoveStep[] = [];
  const above = rows.filter((at) => at < slot);
  const below = rows.filter((at) => at >= slot);
  // Each row above moves down to just before the slot, `slot - 1`; the rows
  // before it shift up by one, so the i-th row above is at `at - i` by then and
  // the ones already placed sit just ahead of the next one.
  for (let i = 0; i < above.length; i++) {
    steps.push({ from: above[i] - i, to: slot - 1 });
  }
  // Each row below moves up to the slot; rows already placed sit before it.
  for (let j = 0; j < below.length; j++) {
    steps.push({ from: below[j], to: slot + j });
  }
  return steps.filter((step) => step.from !== step.to);
}
