import { api, type Track } from "./api";
import type { CardTarget } from "./cardActions";
import { tidalId } from "./refs";

/// A collection's full track list (album, playlist, or mix), as the card
/// actions and a dropped collection both play or add it. Only a TIDAL album
/// has a TIDAL catalogue to read; another source's album is listed by its own
/// source (M2), so it has no track list here yet.
export async function loadTracks(target: CardTarget): Promise<Track[]> {
  if (target.kind === "album") {
    const id = tidalId(target.id);
    return id === null ? [] : api.getAlbumTracks(id);
  }
  if (target.kind === "playlist") return api.getPlaylistTracks(target.id);
  return (await api.getMix(target.id)).tracks;
}
