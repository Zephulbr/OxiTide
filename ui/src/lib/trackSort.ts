import { t } from "./i18n.svelte";
import { compareText } from "./locale.svelte";
import { parseTidalTime } from "./playlistSort";
import type { AlbumRef } from "./refs";
import type { TrackRow } from "./rows";

/// Multi-level track sorting (spec 2026-10-19-oxitide-multi-sort-design.md).
export type SortKey =
  | "title"
  | "artist"
  | "album"
  | "duration"
  | "quality"
  | "added"
  | "released"
  | "popularity"
  | "plays";
export type SortDirection = "asc" | "desc";
export interface SortLevel {
  key: SortKey;
  dir: SortDirection;
}

/// Which track table a list renders in; decides the keys it offers (MS-D11).
export type TableKind =
  | "favorites"
  | "playlist"
  | "oxitide-playlist"
  | "album"
  | "artist"
  | "mix"
  | "search"
  | "library";

/// At most this many levels; adding past it replaces the last (MS-D5).
export const MAX_LEVELS = 3;

export const SORT_KEYS: readonly SortKey[] = [
  "title",
  "artist",
  "album",
  "duration",
  "quality",
  "added",
  "released",
  "popularity",
  "plays",
];

/// Column and sort names; getters, so they follow the language.
export const SORT_LABELS: Record<SortKey, string> = {
  get title() { return t("table.column.title"); },
  get artist() { return t("table.column.artist"); },
  get album() { return t("table.column.album"); },
  get duration() { return t("table.column.duration"); },
  get quality() { return t("table.column.quality"); },
  get added() { return t("table.column.added"); },
  get released() { return t("table.column.released"); },
  get popularity() { return t("table.column.popularity"); },
  get plays() { return t("table.column.plays"); },
};

/// Text, time and quality ascend; dates and counts start newest/most (MS-D8).
export const DEFAULT_DIR: Record<SortKey, SortDirection> = {
  title: "asc",
  artist: "asc",
  album: "asc",
  duration: "asc",
  quality: "asc",
  added: "desc",
  released: "desc",
  popularity: "desc",
  plays: "desc",
};

/// Keys whose values need a fetch before the list can sort by them.
export const DATA_KEYS: readonly SortKey[] = ["released", "plays"];

export function needsData(levels: readonly SortLevel[]): boolean {
  return levels.some((level) => DATA_KEYS.includes(level.key));
}

/// Keys a table offers: only where its rows carry the data and rows can
/// differ (an album page shares one album and one release date; only
/// favorites and playlists know when a track was added).
export function keysFor(kind: TableKind): readonly SortKey[] {
  switch (kind) {
    case "favorites":
    case "playlist":
      return SORT_KEYS;
    case "album":
      return SORT_KEYS.filter((key) => key !== "album" && key !== "released" && key !== "added");
    case "artist":
    case "mix":
    case "search":
      return SORT_KEYS.filter((key) => key !== "added");
    // A Local row carries no quality tier, add date, popularity or release
    // date (the library lists none of them), so those columns would sort blank.
    case "library":
      return SORT_KEYS.filter(
        (key) => key !== "quality" && key !== "added" && key !== "released" && key !== "popularity",
      );
    // An OxiTide playlist's rows come from snapshots (V2-D21): they carry the add
    // date but no quality tier, popularity or release date, and may mix sources.
    case "oxitide-playlist":
      return SORT_KEYS.filter((key) => key !== "quality" && key !== "released" && key !== "popularity");
  }
}

/// Header click (MS-D6): a new key becomes the only level; the sole level
/// cycles default direction → flipped → off; a key already among several
/// levels flips in place so the other levels survive.
export function setPrimary(levels: readonly SortLevel[], key: SortKey): SortLevel[] {
  const at = levels.findIndex((level) => level.key === key);
  if (at < 0) return [{ key, dir: DEFAULT_DIR[key] }];
  if (levels.length === 1) {
    return levels[0].dir === DEFAULT_DIR[key] ? [{ key, dir: flip(levels[0].dir) }] : [];
  }
  return flipLevel(levels, at);
}

/// "+" / Shift+click: append as the next level (an active key flips instead);
/// past MAX_LEVELS the last level is replaced.
export function addLevel(levels: readonly SortLevel[], key: SortKey): SortLevel[] {
  const at = levels.findIndex((level) => level.key === key);
  if (at >= 0) return flipLevel(levels, at);
  const next = { key, dir: DEFAULT_DIR[key] };
  return levels.length >= MAX_LEVELS
    ? [...levels.slice(0, MAX_LEVELS - 1), next]
    : [...levels, next];
}

export function flipLevel(levels: readonly SortLevel[], index: number): SortLevel[] {
  return levels.map((level, i) => (i === index ? { key: level.key, dir: flip(level.dir) } : level));
}

export function removeLevel(levels: readonly SortLevel[], index: number): SortLevel[] {
  return levels.filter((_, i) => i !== index);
}

export function moveLevel(levels: readonly SortLevel[], from: number, to: number): SortLevel[] {
  if (from < 0 || from >= levels.length || to < 0 || to >= levels.length || from === to) {
    return [...levels];
  }
  const next = [...levels];
  const [moved] = next.splice(from, 1);
  next.splice(to, 0, moved);
  return next;
}

function flip(dir: SortDirection): SortDirection {
  return dir === "asc" ? "desc" : "asc";
}

/// Data fetched for the `plays` / `released` keys (lib/sortData.svelte.ts).
/// Both are keyed by ref (V2-D20): play counts by track, release dates by album.
export interface SortContext {
  readonly plays: ReadonlyMap<string, number>;
  /// Album ref → `YYYY-MM-DD`; `null` when the source has no date.
  readonly releaseDates: ReadonlyMap<AlbumRef, string | null>;
}

export const EMPTY_CONTEXT: SortContext = { plays: new Map(), releaseDates: new Map() };

/// The album's release date: the row's own, else the sort's lookup.
export function releaseDateOf(track: TrackRow, context: SortContext): string | undefined {
  const album = track.album_ref;
  return track.released ?? (album === undefined ? undefined : context.releaseDates.get(album)) ?? undefined;
}

type Value = string | number | undefined;

/// The value a key sorts by; `undefined` is "missing" and always sorts last.
export function sortValue(track: TrackRow, key: SortKey, context: SortContext): Value {
  switch (key) {
    case "title":
      return track.title;
    case "artist":
      return track.artists?.[0]?.name;
    case "album":
      return track.album;
    case "duration":
      return track.duration_secs;
    case "quality":
      return track.quality_rank;
    case "added": {
      const time = parseTidalTime(track.added);
      return time === 0 ? undefined : time;
    }
    case "released":
      return releaseDateOf(track, context);
    case "popularity":
      return track.popularity ?? undefined;
    case "plays":
      return context.plays.get(track.track);
  }
}

function compareValues(a: Value, b: Value): number {
  if (typeof a === "string" && typeof b === "string") return compareText(a, b);
  return (a as number) - (b as number);
}

/// Sort `list` by `levels` (stable copy). Missing values sit last in either
/// direction (MS-D9). With an Album level, rows of one album keep album
/// order (disc, then track number) before falling back to source order.
export function sortTracks(
  list: readonly TrackRow[],
  levels: readonly SortLevel[],
  context: SortContext = EMPTY_CONTEXT,
): TrackRow[] {
  if (levels.length === 0) return [...list];
  const albumOrder = levels.some((level) => level.key === "album");
  const factors = levels.map((level) => (level.dir === "asc" ? 1 : -1));
  return list
    .map((track, index) => ({
      track,
      index,
      values: levels.map((level) => sortValue(track, level.key, context)),
    }))
    .sort((a, b) => {
      for (let i = 0; i < levels.length; i++) {
        const left = a.values[i];
        const right = b.values[i];
        if (left === undefined || right === undefined) {
          if (left === right) continue;
          return left === undefined ? 1 : -1;
        }
        const cmp = compareValues(left, right);
        if (cmp !== 0) return cmp * factors[i];
      }
      if (albumOrder) {
        const cmp =
          (a.track.album_order ?? 0) - (b.track.album_order ?? 0) ||
          (a.track.disc_number ?? 0) - (b.track.disc_number ?? 0) ||
          (a.track.track_number ?? 0) - (b.track.track_number ?? 0);
        if (cmp !== 0) return cmp;
      }
      return a.index - b.index;
    })
    .map((entry) => entry.track);
}
