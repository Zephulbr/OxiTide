import type { RemoteApi } from "./api";
import { fromSummary, fromTrack, type RowTrack } from "./convert";
import { PagedTracks } from "./paged.svelte";
import type { RemoteRoute } from "./routes";

const LOCAL_PAGE = 200;

/// What Play means for something with a page of its own, without opening that page: an album's or a playlist's
/// tracks, an artist's best known.
export async function rowsOf(api: RemoteApi, route: RemoteRoute): Promise<RowTrack[]> {
  switch (route.name) {
    case "album":
      return (await api.getAlbumTracks(route.id)).map(fromTrack);
    case "artist":
      return (await api.getArtistTopTracksPage(route.id, 0, 10)).items.map(fromTrack);
    case "playlist": {
      const paged = new PagedTracks((offset, limit) => api.getPlaylistTracksPage(route.id, offset, limit), fromTrack);
      while (!paged.done) await paged.more();
      return paged.rows;
    }
    case "local-album":
      return (await api.libraryAlbum(`local:${route.id}`)).tracks.map(fromSummary);
    case "local-artist": {
      const page = { offset: 0, limit: LOCAL_PAGE };
      const query = { sort: "album", direction: "ascending", artist: `local:${route.id}`, page } as const;
      return (await api.libraryTracks(query)).items.map(fromSummary);
    }
    default:
      return [];
  }
}
