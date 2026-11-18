import { later } from "./later.svelte";
import type { LaterToggle, ShowInFolderAction } from "./menus";
import type { Nav } from "./nav.svelte";
import { playTrackRadio } from "./radio";
import { tidalId, refSource } from "./refs";
import type { TrackRow } from "./rows";
import { t } from "./i18n.svelte";
import { LOCAL_SOURCE } from "./localLibrary";
import { showLocalFile } from "./localFile";
import type { Toasts } from "./toasts.svelte";
import { trackInfo } from "./trackInfo.svelte";

/// The row actions a source can answer for. Radio, Save for Later and the playlist picker
/// are TIDAL's catalogue actions: a row whose ref has no TIDAL id offers none of them, so
/// the shared table never names a source. The Info panel and "Show in folder" are offered
/// for a TIDAL row and a local row alike (the Info panel asks the source that holds the track).
export interface TrackRowActions {
  /// Opens the radio's page; a table without navigation plays the radio.
  startRadio?: () => void;
  later?: LaterToggle;
  trackInfo?: () => void;
  /// Reveals a local track's file; absent for other sources' tracks.
  showInFolder?: ShowInFolderAction;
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
  if (id === null) {
    if (refSource(row.track) !== LOCAL_SOURCE) return { canAddToPlaylist: false };
    return {
      trackInfo: () => trackInfo.open(row),
      showInFolder: {
        run: () => void showLocalFile(row.track, toasts),
        // A row is available while a copy of it is; its primary copy's drive may still be
        // away, and then the refusal comes back as a toast.
        unavailable: row.available ? null : t("localInfo.driveAway"),
      },
      canAddToPlaylist: false,
    };
  }
  return {
    startRadio: nav
      ? () => nav.goto({ name: "radio", id: row.track })
      : () => void playTrackRadio(id, toasts, row.title),
    later: { active: later.has("track", id), toggle: () => void later.toggle("track", id) },
    trackInfo: () => trackInfo.open(row),
    canAddToPlaylist: true,
  };
}
