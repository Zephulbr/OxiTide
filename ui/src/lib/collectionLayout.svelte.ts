import type { IconName } from "./components/Icon.svelte";
import { t } from "./i18n.svelte";

/// TIDAL's "My Collection" pages. Each key is also its route's name. Their arrangement is
/// now TIDAL's pages in the sidebar's sources block (`sidebarLayout.svelte.ts`); this module
/// keeps the catalog, and the old saved layout's reader for its one-time migration.
export type CollectionKey =
  | "playlists"
  | "albums"
  | "tracks"
  | "later"
  | "mixes"
  | "profiles"
  | "purchases";

export const COLLECTION_ITEMS: Record<CollectionKey, { label: string; icon: IconName }> = {
  // Getters, so a language switch relabels the sidebar.
  playlists: { get label() { return t("route.playlists"); }, icon: "list-music" },
  albums: { get label() { return t("route.albums"); }, icon: "disc-3" },
  tracks: { get label() { return t("route.tracks"); }, icon: "music" },
  later: { get label() { return t("route.later"); }, icon: "bookmark" },
  mixes: { get label() { return t("nav.mixesAndRadio"); }, icon: "cassette-tape" },
  profiles: { get label() { return t("nav.profiles"); }, icon: "heart" },
  purchases: { get label() { return t("route.purchases"); }, icon: "copy" },
};

/// The default order; the first `DEFAULT_SPLIT` sat above the line.
export const COLLECTION_KEYS: readonly CollectionKey[] = [
  "playlists",
  "albums",
  "tracks",
  "later",
  "mixes",
  "profiles",
  "purchases",
];
export const DEFAULT_SPLIT = 4;

/// The 1.x / early 2.0 sidebar's saved My Collection layout. Read once, when the sidebar
/// layout has never been saved, and left in place.
export const LAYOUT_KEY = "oxitide.collection-layout";

export interface CollectionLayoutPrefs {
  /// Every key, once, in sidebar order.
  order: CollectionKey[];
  /// How many of `order` sat above the line (always shown); the rest were under "Show more".
  split: number;
  /// The hidden group was expanded.
  open: boolean;
}

export function defaultLayout(): CollectionLayoutPrefs {
  return { order: [...COLLECTION_KEYS], split: DEFAULT_SPLIT, open: false };
}

/// Saved data made safe: unknown and repeated keys dropped, and a key the save lacks (a page
/// added since) appended below the line, so no entry is ever lost.
export function normalizeLayout(raw: unknown): CollectionLayoutPrefs {
  const prefs = defaultLayout();
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return prefs;
  const record = raw as Record<string, unknown>;
  if (!Array.isArray(record.order)) return prefs;
  const order: CollectionKey[] = [];
  for (const key of record.order) {
    if (COLLECTION_KEYS.includes(key as CollectionKey) && !order.includes(key as CollectionKey)) {
      order.push(key as CollectionKey);
    }
  }
  const kept = order.length;
  for (const key of COLLECTION_KEYS) if (!order.includes(key)) order.push(key);
  const split =
    typeof record.split === "number" && Number.isInteger(record.split)
      ? Math.max(0, Math.min(kept, record.split))
      : Math.min(kept, DEFAULT_SPLIT);
  return { order, split, open: record.open === true };
}
