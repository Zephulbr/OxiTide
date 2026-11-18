import { t } from "./i18n.svelte";
import type { Route } from "./nav.svelte";
import { refSource, type Ref } from "./refs";
import type { TrackRow } from "./rows";

/// The source key of the user's own music folders (V2-D11).
export const LOCAL_SOURCE = "local";

/// A library ref is any ref that is not TIDAL's. The album and artist routes
/// send those to the library views; `library_album` and `library_artist`
/// answer every source that has a library.
export function isLibraryRef(ref: Ref): boolean {
  return refSource(ref) !== "tidal";
}

/// Where "Set up Local" leads. T30's Settings → Sources retargets it.
export const LOCAL_SETUP_ROUTE: Route = { name: "settings" };

/// The text for a failure of a library command. The library answers in
/// English (`SourceError`'s message); the two cases a user can act on are
/// translated, and anything else is shown as it came.
export function libraryErrorMessage(message: string): string {
  if (message.includes("still opening")) return t("local.error.opening");
  if (
    message.startsWith("no local ") ||
    message.startsWith("not a local folder") ||
    message.includes("no longer a library root")
  ) {
    return t("local.error.notFound");
  }
  // "Show in folder" refusals (`local_show_in_folder`).
  if (message.includes("holds this file is not connected")) return t("localInfo.driveAway");
  if (message.includes("no longer on its drive")) return t("localInfo.fileGone");
  return message;
}

/// A converter that remembers each input's result. A list that grows by pages
/// converts only its new rows; a re-render reads the rest from the cache.
export function memoizedBy<T extends object, R>(convert: (item: T) => R): (item: T) => R {
  const results = new WeakMap<T, R>();
  return (item) => {
    const known = results.get(item);
    if (known !== undefined) return known;
    const result = convert(item);
    results.set(item, result);
    return result;
  };
}

/// The tracks of a list that can play (a track on a drive that is not
/// connected cannot), and the position to start at: the first playable track
/// at or after `index`. Play-all passes 0.
export function playableFrom(
  rows: readonly TrackRow[],
  index: number,
): { rows: TrackRow[]; start: number } {
  const playable = rows.filter((row) => row.available);
  for (let i = Math.max(0, index); i < rows.length; i++) {
    if (rows[i].available) return { rows: playable, start: playable.indexOf(rows[i]) };
  }
  return { rows: playable, start: 0 };
}
