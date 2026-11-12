import type { AlbumRef, ArtistLink, Track, TrackRef } from "./api";
import { resolveTrack } from "./homeSuggest";
import { menuArtists } from "./nameLinks";
import type { Route } from "./nav.svelte";
import { tidalDtoRef, tidalId } from "./refs";

/// Name-link targets for the playing-track surfaces (queue items, history
/// entries). Items carry refs when their source had them (name-links spec
/// NL-D8); older or page-feed items resolve on click through the
/// session-cached `resolveTrack`, never on render. Only a TIDAL ref can be
/// resolved through TIDAL's catalogue.
export interface LinkSource {
  track_id: TrackRef;
  artist: string;
  album?: string;
  artist_refs?: ArtistLink[];
  album_id?: AlbumRef | null;
}

type GetTrack = (id: number) => Promise<Track>;

async function lookup(item: LinkSource, getTrack: GetTrack): Promise<Track | null> {
  const id = tidalId(item.track_id);
  if (id === null) return null;
  try {
    return await resolveTrack(id, getTrack);
  } catch {
    return null;
  }
}

export async function albumRoute(item: LinkSource, getTrack: GetTrack): Promise<Route | null> {
  if (item.album_id !== undefined && item.album_id !== null) return { name: "album", id: item.album_id };
  const album = (await lookup(item, getTrack))?.album;
  return album ? { name: "album", id: tidalDtoRef(album.id) } : null;
}

/// Whether an item's album name can open a page: its own album ref, or TIDAL's
/// catalogue through a TIDAL track ref. Another source without `album_id` has
/// no album page to open, so the name stays plain text.
export function albumLinkable(item: LinkSource): boolean {
  return (
    (item.album_id !== undefined && item.album_id !== null) ||
    (Boolean(item.album) && tidalId(item.track_id) !== null)
  );
}

/// "Go to" menu targets for an item (the keyboard path to its links). Items
/// without refs still get entries when TIDAL's catalogue can resolve them;
/// another source without its own refs has nothing to resolve.
export function goToTargets(
  item: LinkSource,
  go: (route: Route) => void,
  getTrack: GetTrack,
): { goToAlbum?: () => void; goToArtists: { name: string; open(): void }[] } {
  const follow = (find: Promise<Route | null>) => void find.then((route) => route && go(route));
  const resolvable = tidalId(item.track_id) !== null;
  const hasAlbum = albumLinkable(item);
  const refs = menuArtists(item.artist_refs ?? [], null);
  const goToArtists =
    refs.length > 0
      ? refs.map((a) => ({ name: a.name, open: () => go({ name: "artist", id: a.ref }) }))
      : item.artist && resolvable
        ? [{ name: item.artist, open: () => follow(primaryArtistRoute(item, getTrack)) }]
        : [];
  return {
    goToAlbum: hasAlbum ? () => follow(albumRoute(item, getTrack)) : undefined,
    goToArtists,
  };
}

/// The primary artist, for an item whose joined artist string is one link.
export async function primaryArtistRoute(item: LinkSource, getTrack: GetTrack): Promise<Route | null> {
  const known = item.artist_refs?.[0];
  if (known) return { name: "artist", id: known.ref };
  const artist = (await lookup(item, getTrack))?.artists[0];
  return artist ? { name: "artist", id: tidalDtoRef(artist.id) } : null;
}
