import { api, type ArtistDiscography, type LocalMixShelf, type LocalSoundMixes } from "./api";
import type { Route } from "./nav.svelte";
import { isOxitidePlaylistRef, tidalId } from "./refs";
import { invalidate, prefetch, type Source } from "./viewCache";

/// Page data sources, shared by the pages that read them and the hover
/// prefetch, so both hit the same cache key (lib/viewCache.ts).

/// Local's mix shelves, as Home lists them (M6 T45). They change with each finished play
/// and each scan, so they always revalidate in the background (`freshMs: 0`); the
/// cache only removes the wait. `local_mixes_changed` (and a mix page that finds its
/// mix gone) invalidates this key.
export const LOCAL_MIXES_KEY = "home:local-mixes";
export const localMixesSource = (): Source<LocalMixShelf[]> => ({
  key: LOCAL_MIXES_KEY,
  fetch: () => api.localMixes(),
  freshMs: 0,
});

/// Local's sound mixes and the analysed count (M6 T48). They also change as the library is
/// analysed (`local_analysis_changed`), so they always revalidate too.
export const LOCAL_SOUND_MIXES_KEY = "home:local-sound-mixes";
export const localSoundMixesSource = (): Source<LocalSoundMixes> => ({
  key: LOCAL_SOUND_MIXES_KEY,
  fetch: () => api.localSoundMixes(),
  freshMs: 0,
});

/// Forgets both mix reads: after a write that changes them, or a page that found its mix gone.
export function invalidateLocalMixes() {
  invalidate(LOCAL_MIXES_KEY);
  invalidate(LOCAL_SOUND_MIXES_KEY);
}

export const albumSource = (id: number) => ({
  key: `album:${id}`,
  fetch: () => Promise.all([api.getAlbum(id), api.getAlbumTracks(id)]),
});

export const artistSource = (id: number) => ({
  key: `artist:${id}`,
  fetch: () => Promise.all([api.getArtist(id), api.getArtistProfile(id).catch(() => null)]),
});

export const artistTopTracksSource = (id: number) => ({
  key: `artist:${id}:top`,
  fetch: () => api.getArtistTopTracks(id, 20),
});

export const artistAlbumsSource = (id: number, filter: ArtistDiscography) => ({
  key: `artist:${id}:${filter}`,
  fetch: () => api.getArtistAlbums(id, filter, 50, 0),
});

/// A user's public playlists: the "Public playlists" shelf of a profile.
export const userPublicPlaylistsSource = (userId: number) => ({
  key: `user:${userId}:public-playlists`,
  fetch: () => api.getUserPublicPlaylists(userId),
});

export const similarArtistsSource = (id: number) => ({
  key: `artist:${id}:similar`,
  fetch: () => api.getSimilarArtists(id),
});

export const mixSource = (id: string) => ({
  key: `mix:${id}`,
  fetch: () => api.getMix(id),
});

/// A track radio: the seed track (title, cover, artists for the header) and
/// the station. Cached like a mix, so going back to it (the player bar's
/// "From … radio" link) shows the list that is playing, not a fresh draw.
export const radioSource = (trackId: number) => ({
  key: `radio:${trackId}`,
  fetch: () => Promise.all([api.getTrack(trackId), api.getTrackRadio(trackId)]),
});

/// Playlists are edited (here, in the sidebar, on a phone), so the header is
/// always revalidated in the background; the cache only removes the wait.
export const playlistSource = (id: string) => ({
  key: `playlist:${id}`,
  fetch: () => api.getPlaylist(id),
  freshMs: 0,
});

// Library and personal lists change as you use the app (favourites, plays,
// edits on a phone), so they always revalidate in the background.

/// Shared by Home's "New from artists you follow" shelf and the Feed page.
export const feedSource = () => ({ key: "feed", fetch: () => api.getFeed(), freshMs: 0 });

/// Shared by Home's "Made for you" shelf and the Mixes page.
export const forYouSource = () => ({ key: "for-you", fetch: () => api.getForYou() });

export const favoriteAlbumsSource = () => ({
  key: "favorites:albums",
  fetch: () => api.getFavoriteAlbums(),
  freshMs: 0,
});

export const favoriteArtistsSource = () => ({
  key: "favorites:artists",
  fetch: () => api.getFavoriteArtists(),
  freshMs: 0,
});

/// The account's own profile and the artist that is its page (TIDAL keeps no
/// separate user page). Either half may be null: an account without a
/// profile, or a profile without an artist.
export const myProfileSource = () => ({
  key: "profile:me",
  fetch: async () => {
    const profile = await api.getMyProfile();
    const artist = profile?.artistId ? await api.getArtist(profile.artistId).catch(() => null) : null;
    return { profile, artist };
  },
});

export const favoriteMixesSource = () => ({
  key: "favorites:mixes",
  fetch: () => api.getFavoriteMixes(),
  freshMs: 0,
});

export const collectionSource = (folderId: string, order: "NAME" | undefined) => ({
  key: `collection:${folderId}:${order ?? "date"}`,
  fetch: () => api.getCollectionItems(folderId, order),
  freshMs: 0,
});

/// Warm the page a card or link is about to open. Only the above-the-fold data:
/// an artist's hero and top tracks (its other shelves load on the visit).
export function prefetchRoute(route: Route | null | undefined) {
  if (!route) return;
  switch (route.name) {
    case "album": {
      const id = tidalId(route.id);
      if (id !== null) prefetch(albumSource(id));
      break;
    }
    case "artist": {
      const id = tidalId(route.id);
      if (id !== null) {
        prefetch(artistSource(id));
        prefetch(artistTopTracksSource(id));
      }
      break;
    }
    case "mix":
      prefetch(mixSource(route.id));
      break;
    case "radio": {
      const id = tidalId(route.id);
      if (id !== null) prefetch(radioSource(id));
      break;
    }
    case "playlist":
      // An OxiTide playlist is local data with no TIDAL page to warm.
      if (!isOxitidePlaylistRef(route.id)) prefetch(playlistSource(route.id));
      break;
    case "feed":
      prefetch(feedSource());
      break;
    case "albums":
      prefetch(favoriteAlbumsSource());
      break;
    case "profiles":
      prefetch(favoriteArtistsSource());
      prefetch(myProfileSource());
      break;
    case "mixes":
      prefetch(forYouSource());
      prefetch(favoriteMixesSource());
      break;
    case "playlists":
      prefetch(collectionSource("root", undefined));
      break;
    case "folder":
      prefetch(collectionSource(route.id, undefined));
      break;
  }
}

/// Hover dwell before a prefetch: a sweep across a carousel or down the
/// sidebar must not fire a request per item it passes.
export const PREFETCH_DWELL_MS = 90;

/// `use:prefetchIntent={route}`: prefetch the route's page once the pointer
/// rests on (or keyboard focus reaches) the element.
export function prefetchIntent(node: HTMLElement, initial: Route) {
  let route = initial;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const start = () => {
    clearTimeout(timer);
    timer = setTimeout(() => prefetchRoute(route), PREFETCH_DWELL_MS);
  };
  const stop = () => clearTimeout(timer);
  node.addEventListener("pointerenter", start);
  node.addEventListener("pointerleave", stop);
  node.addEventListener("focus", start);
  node.addEventListener("blur", stop);
  return {
    update(next: Route) {
      route = next;
    },
    destroy() {
      stop();
      node.removeEventListener("pointerenter", start);
      node.removeEventListener("pointerleave", stop);
      node.removeEventListener("focus", start);
      node.removeEventListener("blur", stop);
    },
  };
}
