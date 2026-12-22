import type { IconName } from "./components/Icon.svelte";
import { COLLECTION_ITEMS, COLLECTION_KEYS, DEFAULT_SPLIT } from "./collectionLayout.svelte";
import { t } from "./i18n.svelte";
import type { Route } from "./nav.svelte";
import { LOCAL_SOURCE, refSource } from "./refs";
import { isTidalPage } from "./sourceGate";

/// One of a source's pages in the sidebar (spec 2026-12-09 sidebar sources, SB-D2). The key is
/// its route's name.
export interface SidebarPage {
  readonly key: string;
  readonly label: string;
  readonly icon: IconName;
  readonly route: Route;
  /// Other routes the page stays lit on (a playlist folder under Playlists).
  readonly also?: readonly Route["name"][];
}

/// A source kind's pages: every key once in the default order, and how many sit above the
/// line by default.
export interface PageCatalog {
  /// The source's icon, in its marker slot while the source has nothing to show (SB-D6): the
  /// same one Settings → Sources and the search scope name it with.
  readonly icon: IconName;
  readonly keys: readonly string[];
  readonly split: number;
  readonly pages: Readonly<Record<string, SidebarPage>>;
  /// Pages added after layouts could be saved, each with the page it belongs after: a saved
  /// layout takes it in there, on that page's side of the line. Any other page a save lacks
  /// goes below the line.
  readonly joins?: Readonly<Record<string, string>>;
}

function page(key: string, icon: IconName, label: () => string, also?: Route["name"][]): SidebarPage {
  return {
    key,
    icon,
    // A getter, so a language switch relabels the sidebar.
    get label() {
      return label();
    },
    route: { name: key } as Route,
    ...(also ? { also } : {}),
  };
}

/// TIDAL: Feed, then My Collection's pages. Feed joined TIDAL's pages with the sources block
/// (it was a top item that hid with TIDAL); the default line keeps Feed and today's four shown.
const TIDAL_PAGES: PageCatalog = {
  icon: "tidal",
  keys: ["feed", ...COLLECTION_KEYS],
  split: DEFAULT_SPLIT + 1,
  pages: {
    feed: page("feed", "bell", () => t("route.feed")),
    ...Object.fromEntries(
      COLLECTION_KEYS.map((key) => [
        key,
        page(key, COLLECTION_ITEMS[key].icon, () => COLLECTION_ITEMS[key].label, key === "playlists" ? ["folder"] : undefined),
      ]),
    ),
  },
};

const LOCAL_PAGES: PageCatalog = {
  icon: "hard-drive",
  keys: ["local-albums", "local-artists", "local-tracks", "local-mixes", "local-folders", "local-tag-health"],
  split: 6,
  joins: { "local-mixes": "local-tracks" },
  pages: {
    "local-albums": page("local-albums", "disc-3", () => t("route.albums")),
    "local-artists": page("local-artists", "user", () => t("route.artists")),
    "local-tracks": page("local-tracks", "music", () => t("route.tracks")),
    "local-mixes": page("local-mixes", "cassette-tape", () => t("route.mixes"), ["local-mix"]),
    "local-folders": page("local-folders", "folder", () => t("route.folders"), ["local-folder"]),
    "local-tag-health": page("local-tag-health", "shield-check", () => t("route.tagHealth")),
  },
};

const CATALOGS: Readonly<Record<string, PageCatalog>> = { tidal: TIDAL_PAGES, local: LOCAL_PAGES };

/// The pages of a source kind, or undefined for a kind the sidebar has no pages for yet (it
/// is then left out of the sources block).
export function pageCatalog(kind: string): PageCatalog | undefined {
  return CATALOGS[kind];
}

export function pageActive(entry: SidebarPage, route: Route): boolean {
  return route.name === entry.key || (entry.also?.includes(route.name) ?? false);
}

const LOCAL_ROUTES = new Set<Route["name"]>([
  "local-albums",
  "local-artists",
  "local-tracks",
  "local-folders",
  "local-folder",
  "local-tag-health",
  "local-mixes",
  "local-mix",
]);

/// The source a route belongs to, so the sidebar opens it (SB-D4); null for a shared page
/// (Home, Explore, History, Settings, an OxiTide playlist).
export function routeSourceKey(route: Route): string | null {
  if (LOCAL_ROUTES.has(route.name)) return LOCAL_SOURCE;
  switch (route.name) {
    case "album":
    case "artist":
    case "artist-all":
    case "radio":
      return refSource(route.id) || null;
    default:
      return isTidalPage(route) ? "tidal" : null;
  }
}
