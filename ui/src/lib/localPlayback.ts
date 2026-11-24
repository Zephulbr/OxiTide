import { api } from "./api";
import { playableFrom } from "./localLibrary";
import { t } from "./i18n.svelte";
import { playSource, type PlayFrom } from "./playSource.svelte";
import { rowToQueueItem, type TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";
import { trackFlags } from "./trackFlags.svelte";

/// Plays a Local track list from `index`, or shuffled from its start. A track
/// on a drive that is not connected is left out, and when none can play the
/// user is told so. A track the content filter hides (its file's explicit tag
/// with *Block explicit* on, V2-D13) is left out the same way. `origin` names
/// the list in the player bar's "From" line.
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
  void (async () => {
    // A local row's explicit flag rides in the row (`recordTracks`), so this asks
    // the PC for nothing.
    const prepared = await trackFlags.filterPlayable(from.rows, from.start);
    if (!prepared) {
      toasts.show(t("queue.dropHidden"), { severity: "info" });
      return;
    }
    playSource.set(
      origin,
      prepared.items.map((row) => row.track),
    );
    void api.playTracks(prepared.items.map(rowToQueueItem), shuffle ? 0 : prepared.start, shuffle);
  })();
}
