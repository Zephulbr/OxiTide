import { api } from "./api";
import { playArtistTracks } from "./artistTracks";
import { t } from "./i18n.svelte";
import { playSource } from "./playSource.svelte";
import { tidalId } from "./refs";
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

/// A play from TIDAL's search results. A clicked song plays first, then every
/// other track of its artist (as TIDAL does, issue #3). Play all / Shuffle (no
/// `track`), or a song whose artist list cannot load, queue the result `rows`
/// instead.
export async function playSearchFrom(
  rows: readonly TrackRow[],
  track: TrackRow | undefined,
  query: string,
  toasts: Toasts,
  shuffle = false,
): Promise<void> {
  if (rows.length === 0) return;
  const link = track?.artists?.[0];
  const artistId = link ? tidalId(link.ref) : null;
  if (track && link && artistId !== null) {
    try {
      if (!(await playArtistTracks({ id: artistId, name: link.name }, track))) {
        toasts.show(t("queue.dropHidden"), { severity: "info" });
      }
      return;
    } catch {
      // Fall back to the result list below.
    }
  }
  const start = track ? Math.max(0, rows.indexOf(track)) : 0;
  return playSearchTracks(rows, start, query, toasts, shuffle);
}
