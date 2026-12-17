import type { CollectionEntry, Playlist } from "./api";
import { compareText } from "./locale.svelte";

/// TIDAL timestamps look like "2026-09-29T20:19:47.004+0000"; the bare
/// `+0000` offset is not part of the ES date-time format, so normalize it
/// to `+00:00` before parsing. Missing or unparseable values sort as
/// oldest (0) so stable sort keeps the API's order for them.
export function parseTidalTime(value: string | null | undefined): number {
  if (!value) return 0;
  const normalized = value.replace(/([+-]\d{2})(\d{2})$/, "$1:$2");
  const parsed = Date.parse(normalized);
  return Number.isNaN(parsed) ? 0 : parsed;
}

/// Playlists with the most recent track additions first. Falls back to
/// `lastUpdated` when TIDAL reports no `lastItemAddedAt` (never-added
/// playlists). Ties — including playlists without any timestamp — keep the
/// API's order because Array.prototype.sort is stable.
export function sortPlaylistsByRecency(playlists: readonly Playlist[]): Playlist[] {
  const key = (playlist: Playlist) =>
    parseTidalTime(playlist.lastItemAddedAt ?? playlist.lastUpdated);
  return [...playlists].sort((a, b) => key(b) - key(a));
}

export type PlaylistSortKey = "recent" | "created" | "updated" | "alpha";
export type SortDirection = "asc" | "desc";
export type PlaylistFilter = "all" | "owned" | "followed";

export interface CollectionSortOptions {
  sort: PlaylistSortKey;
  dir: SortDirection;
  /// Last-played epoch ms for a playlist uuid; 0 when never played.
  rank: (uuid: string) => number;
}

type PlaylistEntry = { kind: "playlist" } & Playlist;

function isPlaylist(entry: CollectionEntry): entry is PlaylistEntry {
  return entry.kind === "playlist";
}

/// Sidebar order: folders first in their input order, then playlists by the
/// selected key and direction. Missing timestamps parse as 0 (oldest), and
/// ties keep the API's order because Array.prototype.sort is stable.
export function sortCollectionEntries(
  entries: readonly CollectionEntry[],
  { sort, dir, rank }: CollectionSortOptions,
): CollectionEntry[] {
  const folders = entries.filter((entry) => entry.kind === "folder");
  const playlists = entries.filter(isPlaylist);
  playlists.sort((a, b) => {
    let result: number;
    switch (sort) {
      case "recent":
        result = rank(a.uuid) - rank(b.uuid);
        break;
      case "created":
        result = parseTidalTime(a.created) - parseTidalTime(b.created);
        break;
      case "updated":
        result = parseTidalTime(a.lastUpdated) - parseTidalTime(b.lastUpdated);
        break;
      case "alpha":
        result = compareText(a.title, b.title);
        break;
    }
    return dir === "asc" ? result : -result;
  });
  return [...folders, ...playlists];
}

/// Sidebar filter: `owned` keeps folders and the user's playlists; `followed`
/// keeps only playlists the user does not own (folders hold owned playlists,
/// so they are hidden there).
export function filterCollectionEntries(
  entries: readonly CollectionEntry[],
  filter: PlaylistFilter,
): CollectionEntry[] {
  if (filter === "all") return [...entries];
  if (filter === "owned") {
    return entries.filter((entry) => entry.kind === "folder" || entry.owned);
  }
  return entries.filter((entry) => isPlaylist(entry) && !entry.owned);
}

/// The parts of the sidebar's collection tree that decide which rows it draws.
export interface ShownTree {
  readonly root: readonly CollectionEntry[];
  children(folderId: string): readonly CollectionEntry[] | null;
  isExpanded(folderId: string): boolean;
}

/// One level of the sidebar's tree as it draws it: filtered, then sorted (folders first).
export function shownEntries(
  entries: readonly CollectionEntry[],
  view: { sort: PlaylistSortKey; dir: SortDirection; filter: PlaylistFilter },
  rank: (uuid: string) => number,
): CollectionEntry[] {
  return sortCollectionEntries(filterCollectionEntries(entries, view.filter), { sort: view.sort, dir: view.dir, rank });
}

/// Whether a tree entry is the playlist `uuid`, or a folder holding it at any depth among the
/// folders loaded so far. The tree's line keeps such a top-level entry listed (SB-D11).
export function entryHolds(tree: Pick<ShownTree, "children">, entry: CollectionEntry, uuid: string, depth = 0): boolean {
  if (entry.kind !== "folder") return entry.uuid === uuid;
  if (depth >= 32) return false;
  return (tree.children(entry.id) ?? []).some((child) => entryHolds(tree, child, uuid, depth + 1));
}

/// Whether the sidebar's playlist tree draws playlist `uuid`'s row: at the root or inside
/// folders that are all expanded, and kept by the filter (as `PlaylistTree` renders them).
/// A row scrolled out of view still counts. The tree's line never hides it: it keeps the
/// playlist played from, or the top-level folder holding it, listed (SB-D11).
export function treeShowsPlaylist(tree: ShownTree, filter: PlaylistFilter, uuid: string): boolean {
  const visit = (entries: readonly CollectionEntry[], depth: number): boolean => {
    for (const entry of filterCollectionEntries(entries, filter)) {
      if (entry.kind === "folder") {
        if (depth < 32 && tree.isExpanded(entry.id) && visit(tree.children(entry.id) ?? [], depth + 1)) return true;
      } else if (entry.uuid === uuid) {
        return true;
      }
    }
    return false;
  };
  return visit(tree.root, 0);
}
