import { api } from "./api";
import { parseRoute, type Route } from "./nav.svelte";
import { playlistRecency } from "./playlistRecency.svelte";
import { playlistRefFromLegacy, refId, refSource, trackRefFromLegacy, type PlaylistRef, type TrackRef } from "./refs";
import { t, type MessageKey } from "./i18n.svelte";

export type PlaylistRowState = "source" | "active" | "source-active" | "idle";

/// Sidebar row treatment: playing (source) and open (nav-active) are separate
/// signals, so a row can be both. The playing source keeps its accent label
/// and play glyph; the open highlight is never lost to it.
export function playlistRowState(isSource: boolean, isActive: boolean): PlaylistRowState {
  if (isSource) return isActive ? "source-active" : "source";
  if (isActive) return "active";
  return "idle";
}

export type PlayFromKind =
  | "album"
  | "playlist"
  | "mix"
  | "artist"
  | "favorites"
  | "history"
  | "search"
  | "radio"
  | "section";

/// What started the current queue, for the player bar's "From …" line: the
/// kind (its eyebrow word), the collection's name, and the page it opens
/// (null when there is none, e.g. a section shelf without a page).
export interface PlayFrom {
  kind: PlayFromKind;
  name: string;
  route: Route | null;
}

/// The persisted form: the source plus the track refs it queued, so tracks
/// added later (Add to queue, Play next, the phone remote) are not credited
/// to it. `play_from.track_ids` are `TrackRef`s on the wire (V2-D20).
export interface SavedPlayFrom extends PlayFrom {
  track_ids: TrackRef[];
}

const KINDS: readonly PlayFromKind[] = [
  "album",
  "playlist",
  "mix",
  "artist",
  "favorites",
  "history",
  "search",
  "radio",
  "section",
];

const KIND_LABELS: Record<PlayFromKind, MessageKey> = {
  album: "playFrom.album",
  playlist: "playFrom.playlist",
  mix: "playFrom.mix",
  artist: "playFrom.artist",
  favorites: "playFrom.other",
  history: "playFrom.other",
  search: "playFrom.search",
  radio: "playFrom.other",
  section: "playFrom.other",
};

/// The eyebrow before the source's name ("From album").
export function playFromLabel(kind: PlayFromKind): string {
  return t(KIND_LABELS[kind]);
}

/// A saved source read back from the session, checked field by field. A 1.x
/// `track_ids` array holds bare numbers; those read as `tidal:<n>` (V2-D34).
export function parseSavedPlayFrom(value: unknown): SavedPlayFrom | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  if (!KINDS.includes(record.kind as PlayFromKind)) return null;
  if (typeof record.name !== "string") return null;
  const ids: TrackRef[] = [];
  if (Array.isArray(record.track_ids)) {
    for (const id of record.track_ids) {
      if (typeof id !== "number" && typeof id !== "string") continue;
      const ref = trackRefFromLegacy(id);
      if (ref !== null) ids.push(ref);
    }
  }
  return {
    kind: record.kind as PlayFromKind,
    name: record.name,
    route: parseRoute(record.route),
    track_ids: ids,
  };
}

/// Sessions saved before the "From …" line carried only a playlist ref: it
/// still marks the sidebar row, but credits no tracks. The playlist route
/// keeps TIDAL's UUID as its id.
export function legacyPlaylistSource(ref: PlaylistRef | null): SavedPlayFrom | null {
  if (ref === null || refSource(ref) !== "tidal") return null;
  return { kind: "playlist", name: "", route: { name: "playlist", id: refId(ref) }, track_ids: [] };
}

/// What started the current queue. Every play path that replaces the queue
/// sets it (null when the origin has no page, e.g. a single track); the
/// queue's Clear action clears it. Queue jumps and transport controls leave it
/// alone — they keep the same queue. `onPlay` fires whenever a playlist
/// becomes the source (never on clearing), letting the recency store count
/// every listened-to playlist; `onResume` fires when a saved one comes back.
export function createPlaySource(
  onPlay?: (uuid: string) => void,
  persist?: (source: PlaylistRef | null, from: SavedPlayFrom | null) => void,
  onResume?: (uuid: string) => void,
) {
  let from = $state<PlayFrom | null>(null);
  let trackIds = $state.raw<ReadonlySet<TrackRef>>(new Set());

  const playlistId = $derived(
    from?.kind === "playlist" && from.route?.name === "playlist" ? from.route.id : null,
  );
  /// The persisted form of the source playlist: TIDAL's UUID becomes
  /// `tidal:<uuid>`; an OxiTide playlist id (`oxitide:<uuid>`) passes through.
  const playlistRef = $derived(
    playlistId === null ? null : playlistRefFromLegacy(playlistId),
  );

  function snapshot(): SavedPlayFrom | null {
    return from === null ? null : { ...from, track_ids: [...trackIds] };
  }

  function apply(next: PlayFrom | null, ids: Iterable<TrackRef>) {
    from = next;
    trackIds = new Set(next === null ? [] : ids);
  }

  return {
    get playlistId() { return playlistId; },
    get from() { return from; },
    /// The source to credit for `trackId`: null when the track was not part
    /// of what the source queued.
    fromFor(trackId: TrackRef): PlayFrom | null {
      return from !== null && trackIds.has(trackId) ? from : null;
    },
    set(next: PlayFrom | null, ids: Iterable<TrackRef> = []) {
      apply(next, ids);
      persist?.(playlistRef, snapshot());
      if (playlistId !== null) onPlay?.(playlistId);
    },
    snapshot,
    /// Re-apply a saved source without recording a new play (session restore),
    /// and persist it so the saver cannot clobber the marker on its next write.
    restore(saved: SavedPlayFrom | null) {
      apply(saved === null ? null : { kind: saved.kind, name: saved.name, route: saved.route }, saved?.track_ids ?? []);
      persist?.(playlistRef, snapshot());
      if (playlistId !== null) onResume?.(playlistId);
    },
  };
}

export type PlaySource = ReturnType<typeof createPlaySource>;

export const playSource = createPlaySource(
  (id) => playlistRecency().record(id),
  (id, from) => { void api.setPlaySource(id, from).catch(() => {}); },
  (id) => playlistRecency().resume(id),
);
