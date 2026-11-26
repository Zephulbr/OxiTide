// A one-shot request to open Settings at one row (the search jump: tab, scroll,
// ring, focus). Used by the quality menu's "Output settings…". A request
// instead of a route field: going to Settings while already there is a no-op
// in `nav`, and a route field would be persisted with the history.

import type { SettingsTab } from "./settingsTabs";

/// The TIDAL card's sign-in form, on the Sources tab: where Home's "TIDAL is signed out" row
/// leads (V2 M6 T45). It shows only while TIDAL is on and signed out.
export const TIDAL_SIGN_IN_ROW = "tidal-sign-in";

/// Rows a jump can open that settings search does not list: they show only in one state
/// (a search result must never land on a row that is not there), so only a caller that
/// knows the state asks for them. Each `id` is a literal `id="…"` in the page sources
/// (`settingsIndex.test.ts` checks it).
export const JUMP_ROWS: readonly { id: string; tab: SettingsTab }[] = [{ id: TIDAL_SIGN_IN_ROW, tab: "sources" }];

let pending = $state<string | null>(null);

export const settingsJump = {
  /** The setting id waiting to be shown, if any. */
  get pending(): string | null {
    return pending;
  },
  request(id: string) {
    pending = id;
  },
  /** Take the request (Settings shows it once). */
  take(): string | null {
    const id = pending;
    pending = null;
    return id;
  },
};
