import { later } from "./later.svelte";
import type { LaterToggle } from "./menus";
import type { Nav } from "./nav.svelte";
import { playTrackRadio } from "./radio";
import { tidalId } from "./refs";
import type { TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";
import { trackInfo } from "./trackInfo.svelte";

/// The row actions only TIDAL's catalogue can answer: radio, Save for Later,
/// the track info and the playlist picker. A row whose ref has no TIDAL id
/// offers none of them, so the shared table never names a source.
export interface TrackRowActions {
  /// Opens the radio's page; a table without navigation plays the radio.
  startRadio?: () => void;
  later?: LaterToggle;
  trackInfo?: () => void;
  canAddToPlaylist: boolean;
}

/// A TIDAL track ref names its track by a number (`tidalDtoRef`, `tidalRef`).
/// This is the shape tidalId accepts, tested without parsing the number: the
/// table asks canJoinPlaylist for every row it draws.
const TIDAL_TRACK_REF = /^tidal:\d+$/;

/// Whether a row can join a TIDAL playlist (the picker takes TIDAL tracks only).
export function canJoinPlaylist(row: TrackRow): boolean {
  return TIDAL_TRACK_REF.test(row.track);
}

/// The TIDAL-only actions for a row, read when its menu opens.
export function trackRowActions(row: TrackRow, nav: Nav | undefined, toasts: Toasts): TrackRowActions {
  const id = tidalId(row.track);
  if (id === null) return { canAddToPlaylist: false };
  return {
    startRadio: nav
      ? () => nav.goto({ name: "radio", id: row.track })
      : () => void playTrackRadio(id, toasts, row.title),
    later: { active: later.has("track", id), toggle: () => void later.toggle("track", id) },
    trackInfo: () => trackInfo.open(row),
    canAddToPlaylist: true,
  };
}
