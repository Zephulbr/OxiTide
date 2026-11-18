import { api } from "./api";
import { t } from "./i18n.svelte";
import { playSource } from "./playSource.svelte";
import { rowToQueueItem, type TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";
import { trackFlags } from "./trackFlags.svelte";

/// Plays TIDAL search tracks from `start`. The queue is the rows that pass the
/// content filter, and the player bar names it for the search `query`.
export async function playSearchTracks(
  rows: readonly TrackRow[],
  start: number,
  query: string,
  toasts: Toasts,
  shuffle = false,
): Promise<void> {
  if (rows.length === 0) return;
  const prepared = await trackFlags.filterPlayable(rows, start);
  if (!prepared) {
    toasts.show(t("queue.dropHidden"), { severity: "info" });
    return;
  }
  playSource.set(
    { kind: "search", name: query, route: { name: "explore", q: query } },
    prepared.items.map((row) => row.track),
  );
  void api.playTracks(prepared.items.map(rowToQueueItem), shuffle ? 0 : prepared.start, shuffle);
}
