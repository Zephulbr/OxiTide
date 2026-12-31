import type { OxitidePlaylistEntry, TrackRef } from "../lib/api";
import { tidalId } from "../lib/refs";
import type { RemoteApi } from "./api";
import { fromQueueItem, type RowTrack } from "./convert";

/// A page of one of OxiTide's playlists as rows. Each shows from what the playlist keeps of it, also while its source
/// is off, and says whether it can play now: a TIDAL song while TIDAL is there (`tidal`), one of the PC's files when
/// the PC says so.
export async function entryRows(
  api: Pick<RemoteApi, "getTrackSummaries">,
  tidal: boolean,
  entries: readonly OxitidePlaylistEntry[],
): Promise<RowTrack[]> {
  const files = [...new Set(entries.map((entry) => entry.track))].filter((ref) => tidalId(ref) === null);
  const there = new Map<TrackRef, boolean>();
  if (files.length > 0) {
    // Without an answer they stay as they are kept.
    const found = await api.getTrackSummaries(files).catch(() => null);
    found?.forEach((summary, i) => there.set(files[i], summary?.available ?? false));
  }
  return entries.map(({ track, snapshot }) => ({
    ...fromQueueItem(snapshot),
    available: tidalId(track) === null ? (there.get(track) ?? true) : tidal,
  }));
}
