import { later } from "./later.svelte";
import type { LaterToggle, ShowInFolderAction } from "./menus";
import type { Nav } from "./nav.svelte";
import { playTrackRadio } from "./radio";
import { tidalId, refSource } from "./refs";
import type { TrackRow } from "./rows";
import { t } from "./i18n.svelte";
import { LOCAL_SOURCE } from "./localLibrary";
import { showLocalFile } from "./localFile";
import { openSimilarVibe } from "./localMixes";
import type { Toasts } from "./toasts.svelte";
import { tagEditor } from "./tagEditor.svelte";
import { trackInfo } from "./trackInfo.svelte";

/// The row actions a source can answer for. Radio and Save for Later are TIDAL's catalogue
/// actions: a row whose ref has no TIDAL id offers neither, so the shared table never names
/// a source. The Info panel and "Show in folder" are offered for a TIDAL row and a local row
/// alike (the Info panel asks the source that holds the track). Every row can join an OxiTide
/// playlist (V2-D21); only a TIDAL row can also join a TIDAL one, which the picker settles.
export interface TrackRowActions {
  /// Opens the radio's page; a table without navigation plays the radio.
  startRadio?: () => void;
  /// Opens the *Similar vibe* mix seeded by the row (V2-D15); a local row only, with
  /// navigation.
  similarVibe?: () => void;
  later?: LaterToggle;
  trackInfo?: () => void;
  /// Reveals a local track's file; absent for other sources' tracks.
  showInFolder?: ShowInFolderAction;
  /// Opens the tag editor on the row (V2-D39); a local row only, never a TIDAL one.
  editTags?: () => void;
  canAddToPlaylist: boolean;
}

/// The TIDAL-only actions for a row, read when its menu opens.
export function trackRowActions(row: TrackRow, nav: Nav | undefined, toasts: Toasts): TrackRowActions {
  const id = tidalId(row.track);
  if (id === null) {
    if (refSource(row.track) !== LOCAL_SOURCE) return { canAddToPlaylist: true };
    return {
      similarVibe: openSimilarVibe(row.track, nav ? (route) => nav.goto(route) : undefined),
      trackInfo: () => trackInfo.open(row),
      showInFolder: {
        run: () => void showLocalFile(row.track, toasts),
        // A row is available while a copy of it is; its primary copy's drive may still be
        // away, and then the refusal comes back as a toast.
        unavailable: row.available ? null : t("localInfo.driveAway"),
      },
      editTags: () => void tagEditor.open([row.track]),
      canAddToPlaylist: true,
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
