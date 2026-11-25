import type { AppGate, SourceInfo } from "./api";
import type { Route } from "./nav.svelte";
import { isOxitidePlaylistRef, refSource } from "./refs";

/// What the window shows (V2-D2, V2-D36, V2-D37). `boot` is until the start gate
/// has been read.
export type AppView = "boot" | "onboarding" | "login" | "app";

/// The start gate's answer as the view it names. The backend decides which one
/// applies (`get_app_gate`); the UI only renders it.
export function viewForGate(gate: AppGate): Exclude<AppView, "boot"> {
  if (gate === "onboarding") return "onboarding";
  if (gate === "tidal_login") return "login";
  return "app";
}

/// Enabled means not `disabled`, the same rule the backend applies (`enabled_infos`).
export function tidalEnabled(sources: readonly Pick<SourceInfo, "key" | "state">[]): boolean {
  const tidal = sources.find((source) => source.key === "tidal");
  return tidal === undefined || tidal.state !== "disabled";
}

/// Routes that name a TIDAL page without a ref. A route not listed here is not TIDAL's,
/// so a page added for another source is never replaced by TIDAL's sign-in. Explore is
/// not listed: it holds every source's search (T32), and shows TIDAL's browse rows only
/// while TIDAL can answer. Neither is Home (V2-D11, M6 T45): it holds every source's
/// shelves and reads TIDAL's only while TIDAL can answer, so it never turns into
/// TIDAL's sign-in.
const TIDAL_ROUTES = new Set<Route["name"]>([
  "feed",
  "playlists",
  "folder",
  "albums",
  "tracks",
  "later",
  "mixes",
  "profiles",
  "purchases",
  "mix",
  "section",
  "page",
]);

/// Whether the route is one of TIDAL's pages. Routes that carry a ref are TIDAL's when
/// the ref is `tidal:`; history and Settings are shared and stay open with TIDAL signed out.
export function isTidalPage(route: Route): boolean {
  switch (route.name) {
    case "album":
    case "artist":
    case "artist-all":
    case "radio":
      return refSource(route.id) === "tidal";
    // TIDAL's playlist route keeps its bare UUID; an OxiTide playlist carries
    // its full ref (V2-D21) and depends on no source, so it is never TIDAL's.
    case "playlist":
      return !isOxitidePlaylistRef(route.id);
    default:
      return TIDAL_ROUTES.has(route.name);
  }
}

/// Where a finished setup lands: Home, which holds every source's shelves (V2-D11). A
/// Local-only user lands on Home too; its empty state links to Local's albums.
export function startRouteFor(_defaultSource: string): Route {
  return { name: "home" };
}

/// Login and onboarding have no room for the mini player, so it leaves whenever either shows.
export function leavesMini(view: AppView): boolean {
  return view === "login" || view === "onboarding";
}
