import { api } from "./api";
import { playableFrom } from "./localLibrary";
import { t } from "./i18n.svelte";
import { playSource, type PlayFrom } from "./playSource.svelte";
import { rowToQueueItem, type TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";

/// Plays a Local track list from `index`, or shuffled from its start. A track
/// on a drive that is not connected is left out, and when none can play the
/// user is told so. `origin` names the list in the player bar's "From" line.
export function playLocalRows(
  origin: PlayFrom | null,
  rows: readonly TrackRow[],
  index: number,
  toasts: Toasts,
  shuffle = false,
): void {
  const from = playableFrom(rows, index);
  if (from.rows.length === 0) {
    toasts.show(t("local.playable.none"), { severity: "info" });
    return;
  }
  playSource.set(origin, from.rows.map((row) => row.track));
  void api.playTracks(from.rows.map(rowToQueueItem), shuffle ? 0 : from.start, shuffle);
}
