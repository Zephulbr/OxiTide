import type { LaterKind, PageItem } from "./api";
import { isRef, tidalDtoRef, type AlbumRef, type ArtistRef, type Ref, type TrackRef } from "./refs";
import { t } from "./i18n.svelte";

export const NAV_KEY = "oxitide.nav";

type NavStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/// Tabs of the artist catalog page; route values, so they live with the route.
export type ArtistTab = "tracks" | "albums" | "eps" | "appears" | "playlists" | "mixes";
const ARTIST_TABS: readonly ArtistTab[] = [
  "tracks",
  "albums",
  "eps",
  "appears",
  "playlists",
  "mixes",
];

/// Tabs of the History page; route values, so they live with the route.
export type HistoryTab = "recent" | "stats";
const HISTORY_TABS: readonly HistoryTab[] = ["recent", "stats"];

/// A TIDAL page a page link opens (`pages/genre_jazz`); Rust re-validates it.
export type PagePath = `pages/${string}`;
const PAGE_PATH = /^pages\/[A-Za-z0-9_-]+(\/[A-Za-z0-9_-]+)*$/;

export function isPagePath(value: unknown): value is PagePath {
  return typeof value === "string" && value.length <= 166 && PAGE_PATH.test(value);
}

/// Where a section's "View all" reloads it from: a fixed feed or a linked page.
/// `listeningHistory` is TIDAL's every-history-mix page (Home's history row).
export type SectionSource = "home" | "explore" | "forYou" | "listeningHistory" | PagePath;

function isSectionSource(value: unknown): value is SectionSource {
  return (
    value === "home" ||
    value === "explore" ||
    value === "forYou" ||
    value === "listeningHistory" ||
    isPagePath(value)
  );
}

/// The search Explore shows: its query, type chip and scope live in the route,
/// so Back from a result returns to the results, not Explore's front page.
export type ExploreKind = "tracks" | "albums" | "artists" | "playlists";
const EXPLORE_KINDS: readonly ExploreKind[] = ["tracks", "albums", "artists", "playlists"];

/// A folder above the one shown (the Folders page's path line).
export interface FolderCrumb {
  id: string;
  label: string;
}

/// The deepest path a saved folder route keeps, and the longest crumb id: a damaged
/// or very deep entry drops its trail (the page still opens) instead of growing the
/// saved history.
const MAX_TRAIL = 12;
const MAX_CRUMB_ID = 1024;

function parseTrail(value: unknown): FolderCrumb[] | undefined {
  if (!Array.isArray(value) || value.length === 0 || value.length > MAX_TRAIL) return undefined;
  const trail: FolderCrumb[] = [];
  for (const crumb of value) {
    const record = crumb as Record<string, unknown> | null;
    if (
      typeof record !== "object" ||
      record === null ||
      typeof record.id !== "string" ||
      record.id.length === 0 ||
      record.id.length > MAX_CRUMB_ID ||
      typeof record.label !== "string"
    ) {
      return undefined;
    }
    trail.push({ id: record.id, label: record.label });
  }
  return trail;
}

/// A search scope as a route carries it (UP-D1): "all" or a source-key shape,
/// as `valid_search_scope` in Rust stores it.
const SCOPE_SHAPE = /^[a-z0-9_-]{1,32}$/;

/// The Save for Later page's type chip (absent: All).
const LATER_KINDS: readonly LaterKind[] = ["track", "album", "artist", "playlist"];

export type Route =
  | { name: "home" }
  /// `scope`: the search scope the results answer ("all" or a source key, UP-D1).
  | { name: "explore"; q?: string; kind?: ExploreKind; scope?: string }
  | { name: "feed" }
  | { name: "history"; tab: HistoryTab }
  | { name: "playlists" }
  | { name: "folder"; id: string; label?: string }
  | { name: "albums" }
  | { name: "tracks" }
  /// The Local library's pages (V2-D41). A folder's id is the library's own
  /// and opaque; `label` is its name, shown in the title and the header.
  /// `genres`: only what has a track with all of them, by the names the library gives.
  | { name: "local-albums"; genres?: string[] }
  | { name: "local-artists"; genres?: string[] }
  | { name: "local-tracks"; genres?: string[] }
  | { name: "local-folders" }
  /// `trail`: the folders above it, outermost first, for the page's path line.
  | { name: "local-folder"; id: string; label?: string; trail?: FolderCrumb[] }
  /// The tag health page (V2-D40): the Local library's tag problems and their fixes.
  | { name: "local-tag-health" }
  /// Every one of Local's mixes (V2-D15).
  | { name: "local-mixes" }
  /// One of Local's mixes (V2-D15). `id` is the mix's own id (`recent`, `genre:jazz`,
  /// `decade:1990`, `artist:<id>`), not a ref; it is opaque text that may hold spaces.
  | { name: "local-mix"; id: string }
  /// The OxiTide playlists deleted in the last 30 days (BK-D18).
  | { name: "deleted-playlists" }
  | { name: "later"; kind?: LaterKind }
  | { name: "mixes" }
  | { name: "profiles" }
  | { name: "purchases" }
  | { name: "album"; id: AlbumRef }
  | { name: "playlist"; id: string }
  | { name: "artist"; id: ArtistRef }
  | { name: "artist-all"; id: ArtistRef; tab: ArtistTab }
  | { name: "mix"; id: string }
  /// A track radio (TIDAL's station seeded on track `id`), shown like a mix.
  | { name: "radio"; id: TrackRef }
  | { name: "section"; source: SectionSource; title: string }
  | { name: "page"; path: PagePath; title: string }
  | { name: "settings" };

export interface Nav {
  readonly route: Route;
  readonly queueOpen: boolean;
  readonly nowPlayingOpen: boolean;
  readonly canBack: boolean;
  readonly canForward: boolean;
  /// Identity of the current history entry: unique per pushed entry for the
  /// app run (not persisted), kept by `replace`, revisited by back/forward.
  /// Keys per-entry view state such as the restored scroll position.
  readonly entry: number;
  goto(next: Route): void;
  /// Swap the current history entry without pushing a new one (tab switches).
  replace(next: Route): void;
  back(): void;
  forward(): void;
  toggleQueue(): void;
  toggleNowPlaying(): void;
  closeNowPlaying(): void;
  /// Return to home and drop the persisted history (logout).
  reset(): void;
}

export function sameRoute(a: Route, b: Route): boolean {
  if (a.name !== b.name) return false;
  if (a.name === "section" && b.name === "section") {
    return a.source === b.source && a.title === b.title;
  }
  if (a.name === "page" && b.name === "page") return a.path === b.path;
  if (a.name === "artist-all" && b.name === "artist-all") {
    return a.id === b.id && a.tab === b.tab;
  }
  if (a.name === "history" && b.name === "history") {
    return a.tab === b.tab;
  }
  if (a.name === "later" && b.name === "later") return a.kind === b.kind;
  if (a.name === "explore" && b.name === "explore") {
    return (a.q ?? "") === (b.q ?? "") && a.kind === b.kind && a.scope === b.scope;
  }
  if (isGenreList(a) && isGenreList(b)) return JSON.stringify(a.genres ?? []) === JSON.stringify(b.genres ?? []);
  if ("id" in a && "id" in b) return a.id === b.id;
  return true;
}

const NUMERIC_ID = /^\d+$/;

/// The longest folder id a saved route may carry (the library refuses longer
/// ones, commands.rs), so a damaged entry cannot grow the saved history.
const MAX_FOLDER_ID = 8192;

/// The longest genre a saved route may carry, and how many (the library refuses more, commands.rs).
const MAX_GENRE = 200;
const MAX_GENRES = 20;
const isGenre = (value: unknown): value is string =>
  typeof value === "string" && value.trim() !== "" && value.length <= MAX_GENRE;

/// Local's lists that genres narrow.
type GenreList = Extract<Route, { genres?: string[] }>;
const isGenreList = (route: Route): route is GenreList =>
  route.name === "local-albums" || route.name === "local-artists" || route.name === "local-tracks";

/// The route of one of Local's lists narrowed to `genres`; for none, the plain list's.
export function genreListRoute(name: GenreList["name"], genres: readonly string[]): Route {
  return genres.length > 0 ? { name, genres: [...genres] } : { name };
}

/// The longest mix id a saved route may carry (a genre's own text is in it).
export const MAX_MIX_ID = 256;

/// Map a page-feed item to a route only when the type and id shape agree.
/// Mix items open the mix page; page links open their TIDAL page; tracks,
/// videos, and unknown types stay inert.
export function routeForPageItem(item: PageItem): Route | null {
  if (isPagePath(item.api_path)) {
    return { name: "page", path: item.api_path, title: item.title || t("route.explore") };
  }
  if (item.id.length === 0) return null;
  const type = item.item_type.toUpperCase();
  if (type === "MIX" || type === "MIX_LIST") {
    return { name: "mix", id: item.id };
  }
  if (type.includes("ARTIST") && NUMERIC_ID.test(item.id)) {
    return { name: "artist", id: tidalDtoRef(Number(item.id)) };
  }
  if ((type.includes("PLAYLIST") || type.includes("EDITORIAL")) && !NUMERIC_ID.test(item.id)) {
    return { name: "playlist", id: item.id };
  }
  if (type.includes("ALBUM") && NUMERIC_ID.test(item.id)) {
    return { name: "album", id: tidalDtoRef(Number(item.id)) };
  }
  return null;
}

/// A persisted route id: the ref form, or a 1.x positive integer id
/// (`oxitide.nav` data saved before refs). The id kind is checked by the
/// route it belongs to.
function persistedRef(value: unknown): Ref | null {
  if (typeof value === "number") {
    return Number.isInteger(value) && value > 0 ? tidalDtoRef(value) : null;
  }
  if (typeof value === "string") return isRef(value) ? value : null;
  return null;
}

/// A persisted route checked field by field; anything malformed is null.
export function parseRoute(value: unknown): Route | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  switch (record.name) {
    case "home":
      return { name: "home" };
    case "explore": {
      const q = typeof record.q === "string" && record.q.trim().length > 0 ? record.q : undefined;
      if (!q) return { name: "explore" };
      const route: Extract<Route, { name: "explore" }> = { name: "explore", q };
      const kind = record.kind;
      if (typeof kind === "string" && EXPLORE_KINDS.includes(kind as ExploreKind)) route.kind = kind as ExploreKind;
      const scope = record.scope;
      if (typeof scope === "string" && SCOPE_SHAPE.test(scope)) route.scope = scope;
      return route;
    }
    case "feed":
      return { name: "feed" };
    case "history": {
      const tab = record.tab;
      if (typeof tab === "string" && HISTORY_TABS.includes(tab as HistoryTab)) {
        return { name: "history", tab: tab as HistoryTab };
      }
      return null;
    }
    case "playlists":
      return { name: "playlists" };
    case "albums":
      return { name: "albums" };
    case "tracks":
      return { name: "tracks" };
    case "local-albums":
    case "local-artists":
    case "local-tracks":
      return genreListRoute(
        record.name,
        Array.isArray(record.genres) ? record.genres.slice(0, MAX_GENRES).filter(isGenre) : [],
      );
    case "local-folders":
      return { name: "local-folders" };
    case "local-tag-health":
      return { name: "local-tag-health" };
    case "local-mixes":
      return { name: "local-mixes" };
    case "local-mix":
      return typeof record.id === "string" && record.id.length > 0 && record.id.length <= MAX_MIX_ID
        ? { name: "local-mix", id: record.id }
        : null;
    case "local-folder": {
      if (typeof record.id !== "string" || record.id.length === 0 || record.id.length > MAX_FOLDER_ID) {
        return null;
      }
      const route: Extract<Route, { name: "local-folder" }> = { name: "local-folder", id: record.id };
      if (typeof record.label === "string") route.label = record.label;
      const trail = parseTrail(record.trail);
      if (trail) route.trail = trail;
      return route;
    }
    case "deleted-playlists":
      return { name: "deleted-playlists" };
    case "later": {
      const kind = record.kind;
      return typeof kind === "string" && LATER_KINDS.includes(kind as LaterKind)
        ? { name: "later", kind: kind as LaterKind }
        : { name: "later" };
    }
    case "mixes":
      return { name: "mixes" };
    case "profiles":
      return { name: "profiles" };
    case "purchases":
      return { name: "purchases" };
    case "settings":
      return { name: "settings" };
    case "folder":
      if (typeof record.id !== "string" || record.id.length === 0) return null;
      return typeof record.label === "string"
        ? { name: "folder", id: record.id, label: record.label }
        : { name: "folder", id: record.id };
    case "playlist":
      return typeof record.id === "string" && record.id.length > 0
        ? { name: "playlist", id: record.id }
        : null;
    case "mix":
      return typeof record.id === "string" && record.id.length > 0
        ? { name: "mix", id: record.id }
        : null;
    case "section": {
      const source = record.source;
      if (isSectionSource(source)) {
        const title = record.title;
        if (typeof title === "string" && title.length > 0) {
          return { name: "section", source, title };
        }
      }
      return null;
    }
    case "page":
      return isPagePath(record.path) && typeof record.title === "string" && record.title.length > 0
        ? { name: "page", path: record.path, title: record.title }
        : null;
    case "album": {
      const id = persistedRef(record.id);
      return id !== null ? { name: "album", id } : null;
    }
    case "artist": {
      const id = persistedRef(record.id);
      return id !== null ? { name: "artist", id } : null;
    }
    case "radio": {
      const id = persistedRef(record.id);
      return id !== null ? { name: "radio", id } : null;
    }
    case "artist-all": {
      const id = persistedRef(record.id);
      const tab = record.tab;
      if (
        id !== null &&
        typeof tab === "string" &&
        ARTIST_TABS.includes(tab as ArtistTab)
      ) {
        return { name: "artist-all", id, tab: tab as ArtistTab };
      }
      return null;
    }
    default:
      return null;
  }
}

interface StoredNav {
  history: Route[];
  index: number;
}

function load(storage: NavStorage): StoredNav | null {
  try {
    const raw = storage.getItem(NAV_KEY);
    if (raw === null) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return null;
    const record = parsed as Record<string, unknown>;
    if (!Array.isArray(record.history) || record.history.length === 0) return null;
    const history: Route[] = [];
    for (const entry of record.history) {
      const route = parseRoute(entry);
      if (route === null) return null;
      history.push(route);
    }
    const index = record.index;
    if (
      typeof index !== "number" ||
      !Number.isInteger(index) ||
      index < 0 ||
      index >= history.length
    ) {
      return null;
    }
    return { history, index };
  } catch {
    return null;
  }
}

/// Route history. `goto` on the current route is a no-op; any new navigation
/// truncates forward entries. Queue visibility is orthogonal. With `storage`,
/// history and index persist across launches and hydrate on construction;
/// `reset` clears them (logout). Without it the nav stays in memory.
export function createNav(storage?: NavStorage): Nav {
  const stored = storage ? load(storage) : null;
  const initial: Route[] = stored ? stored.history : [{ name: "home" }];
  let history = $state<Route[]>(initial);
  let index = $state(stored ? stored.index : 0);
  let entries = $state<number[]>(initial.map((_, i) => i));
  let nextEntry = initial.length;
  let queueOpen = $state(false);
  let nowPlayingOpen = $state(false);

  function persist() {
    try {
      storage?.setItem(NAV_KEY, JSON.stringify({ history, index }));
    } catch {
      // A full or unavailable storage must not break navigation.
    }
  }

  function goto(next: Route) {
    if (sameRoute(history[index], next)) return;
    history = [...history.slice(0, index + 1), next];
    entries = [...entries.slice(0, index + 1), nextEntry++];
    index = history.length - 1;
    persist();
  }

  function replace(next: Route) {
    if (sameRoute(history[index], next)) return;
    history = history.map((route, i) => (i === index ? next : route));
    persist();
  }

  function back() {
    if (index > 0) {
      index -= 1;
      persist();
    }
  }

  function forward() {
    if (index < history.length - 1) {
      index += 1;
      persist();
    }
  }

  function reset() {
    history = [{ name: "home" }];
    entries = [nextEntry++];
    index = 0;
    try {
      storage?.removeItem(NAV_KEY);
    } catch {
      // Same as persist: storage failures are not navigation failures.
    }
  }

  return {
    get route() {
      return history[index];
    },
    get queueOpen() {
      return queueOpen;
    },
    get nowPlayingOpen() {
      return nowPlayingOpen;
    },
    get canBack() {
      return index > 0;
    },
    get canForward() {
      return index < history.length - 1;
    },
    get entry() {
      return entries[index];
    },
    goto,
    replace,
    back,
    forward,
    toggleQueue() {
      queueOpen = !queueOpen;
    },
    toggleNowPlaying() {
      nowPlayingOpen = !nowPlayingOpen;
    },
    closeNowPlaying() {
      nowPlayingOpen = false;
    },
    reset,
  };
}
