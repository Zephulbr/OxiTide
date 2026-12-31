import type { PageItem } from "../lib/api";
import { isPagePath, type PagePath } from "../lib/pageLinks";
import { parseRef, tidalId, type Ref } from "../lib/refs";

/// The remote's hash routes (spec §6.5: no routing library).
export type RemoteRoute =
  | { name: "now" }
  | { name: "queue" }
  | { name: "search" }
  | { name: "home" }
  | { name: "explore" }
  | { name: "foryou" }
  | { name: "mixes" }
  /// A TIDAL page a page link opens (a genre, mood or decade). The PC's reply has
  /// no title, so the link's own name travels with it.
  | { name: "page"; path: PagePath; title: string }
  | { name: "library" }
  | { name: "history" }
  /// The long lists of the TIDAL collection. Its other shelves are the Library itself.
  | { name: "favorites"; kind: "tracks" | "mixes" }
  | { name: "playlists"; folder: string }
  | { name: "album"; id: number }
  | { name: "artist"; id: number }
  | { name: "playlist"; id: string }
  /// One of OxiTide's own playlists. `id` is the part of the ref after `oxitide:`.
  | { name: "oxitide"; id: string }
  | { name: "mix"; id: string }
  // The Local source's library (V2-D13). `id` is the part of the ref after `local:`.
  | { name: "local-tracks" }
  | { name: "local-album"; id: string }
  | { name: "local-artist"; id: string }
  // Local's mixes (V2-D15). A mix's id is the PC's own text (`recent`, `genre:drum and bass`),
  // not a token: it travels percent-encoded and the PC decides whether it is a mix.
  | { name: "local-mixes" }
  | { name: "local-mix"; id: string };

/// The longest mix id the hash carries (a genre's own text is in it); the same bound
/// as the desktop's saved route.
const MAX_MIX_ID = 256;

const SIMPLE = ["now", "queue", "search", "home", "explore", "foryou", "mixes", "library", "history"] as const;
const NUMERIC = /^\d+$/;
const TOKEN = /^[A-Za-z0-9_-]{1,80}$/;

/// A Local album or artist ref's route, or null for any other ref or an id the hash
/// cannot carry safely. The id is what the library issued, so a strict token is enough.
export function localRoute(kind: "album" | "artist", ref: string): RemoteRoute | null {
  const colon = ref.indexOf(":");
  if (colon < 0 || ref.slice(0, colon) !== "local") return null;
  const id = ref.slice(colon + 1);
  return TOKEN.test(id) ? { name: kind === "album" ? "local-album" : "local-artist", id } : null;
}

/// The page of an album or an artist, TIDAL's or one of the PC's files.
export function refRoute(kind: "album" | "artist", ref: Ref): RemoteRoute | null {
  const id = tidalId(ref);
  return id === null ? localRoute(kind, ref) : { name: kind, id };
}

export function oxitideRoute(ref: string): RemoteRoute | null {
  const { source, id = "" } = parseRef(ref) ?? {};
  return source === "oxitide" && TOKEN.test(id) ? { name: "oxitide", id } : null;
}

/// A bare address, a pairing link and anything unknown open Home (RM2-D7).
export function parseHash(hash: string): RemoteRoute {
  const parts = safeDecode(hash.replace(/^#\/?/, "").split("/").filter(Boolean));
  const [head = "home", arg] = parts;
  if ((SIMPLE as readonly string[]).includes(head) && parts.length === 1) {
    return { name: head as (typeof SIMPLE)[number] };
  }
  switch (head) {
    case "local":
      if (parts.length === 2 && arg === "tracks") return { name: "local-tracks" };
      // The pages these were are the Library's own shelves now.
      if (parts.length === 2 && (arg === "albums" || arg === "artists")) return { name: "library" };
      if (parts.length === 2 && arg === "mixes") return { name: "local-mixes" };
      if (parts.length === 3 && arg === "mix" && parts[2].length <= MAX_MIX_ID) {
        return { name: "local-mix", id: parts[2] };
      }
      if (parts.length === 3 && (arg === "album" || arg === "artist") && TOKEN.test(parts[2])) {
        return { name: arg === "album" ? "local-album" : "local-artist", id: parts[2] };
      }
      break;
    case "favorites":
      if (arg === "tracks" || arg === "mixes") return { name: "favorites", kind: arg };
      if (arg === "albums" || arg === "artists") return { name: "library" };
      break;
    case "playlists":
      return arg && TOKEN.test(arg) && arg !== "root" ? { name: "playlists", folder: arg } : { name: "library" };
    case "album":
    case "artist":
      if (arg && NUMERIC.test(arg)) return { name: head, id: Number(arg) };
      break;
    case "playlist":
    case "oxitide":
    case "mix":
      if (arg && TOKEN.test(arg)) return { name: head, id: arg };
      break;
    case "page": {
      const path = `pages/${arg ?? ""}`;
      if (isPagePath(path)) return { name: "page", path, title: parts[2] ?? "" };
      break;
    }
  }
  return { name: "home" };
}

/// `decodeURIComponent` throws on a bad escape; a mangled hash is Home.
function safeDecode(parts: string[]): string[] {
  try {
    return parts.map(decodeURIComponent);
  } catch {
    return [];
  }
}

export function hrefFor(route: RemoteRoute): string {
  switch (route.name) {
    case "local-mixes":
      return "#/local/mixes";
    case "local-mix":
      return `#/local/mix/${encodeURIComponent(route.id)}`;
    case "local-tracks":
      return "#/local/tracks";
    case "local-album":
      return `#/local/album/${encodeURIComponent(route.id)}`;
    case "local-artist":
      return `#/local/artist/${encodeURIComponent(route.id)}`;
    case "favorites":
      return `#/favorites/${route.kind}`;
    case "playlists":
      return `#/playlists/${encodeURIComponent(route.folder)}`;
    case "page":
      return `#/page/${encodeURIComponent(route.path.slice("pages/".length))}/${encodeURIComponent(route.title)}`;
    case "album":
    case "artist":
    case "playlist":
    case "oxitide":
    case "mix":
      return `#/${route.name}/${encodeURIComponent(String(route.id))}`;
    default:
      return `#/${route.name}`;
  }
}

/// Where a feed item leads (mirrors the desktop's `routeForPageItem`).
export function routeForItem(item: PageItem): RemoteRoute | null {
  if (isPagePath(item.api_path)) return { name: "page", path: item.api_path, title: item.title };
  if (!item.id) return null;
  const type = item.item_type.toUpperCase();
  if (type === "MIX" || type === "MIX_LIST") return { name: "mix", id: item.id };
  if (type.includes("ARTIST") && NUMERIC.test(item.id)) return { name: "artist", id: Number(item.id) };
  if ((type.includes("PLAYLIST") || type.includes("EDITORIAL")) && !NUMERIC.test(item.id)) {
    return { name: "playlist", id: item.id };
  }
  if (type.includes("ALBUM") && NUMERIC.test(item.id)) return { name: "album", id: Number(item.id) };
  return null;
}

/// The three tabs (RM2-D4), in the order they lie beside each other.
export const TABS = ["home", "explore", "library"] as const;
export type Tab = (typeof TABS)[number];
/// Home's lists.
export const FEEDS = ["home", "foryou", "mixes"] as const;
export type HomeFeed = (typeof FEEDS)[number];

/// The tab whose own page a route is, or null for a page that opens over one. Browsing and search are one.
export function tabIn(route: RemoteRoute): Tab | null {
  switch (route.name) {
    case "home":
    case "foryou":
    case "mixes":
      return "home";
    case "explore":
    case "search":
      return "explore";
    case "library":
      return "library";
    default:
      return null;
  }
}

/// The address of the tab a page opened by its address lies over, since nothing says where it was opened from.
export function tabFor(route: RemoteRoute): string {
  switch (route.name) {
    case "page":
      return "#/explore";
    case "history":
    case "favorites":
    case "playlists":
    case "oxitide":
    case "local-tracks":
    case "local-album":
    case "local-artist":
    case "local-mixes":
    case "local-mix":
      return "#/library";
    default:
      return `#/${tabIn(route) ?? "home"}`;
  }
}
