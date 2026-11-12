import type { ArtistLink } from "./api";
import type { Route } from "./nav.svelte";
import type { AlbumRef, ArtistRef } from "./refs";

/// The album/artist the current page shows, so names pointing at it render as
/// plain text instead of linking to themselves (name-links spec NL-D4).
export interface HereTargets {
  albumRef: AlbumRef | null;
  artistRef: ArtistRef | null;
}

export function hereTargets(route: Route): HereTargets {
  return {
    albumRef: route.name === "album" ? route.id : null,
    artistRef: route.name === "artist" || route.name === "artist-all" ? route.id : null,
  };
}

/// Artists worth a "Go to" menu entry: not the current page, first three
/// (NL-D6), deduplicated by ref (some credits repeat an artist).
export function menuArtists(artists: ArtistLink[], here: HereTargets | null): ArtistLink[] {
  const seen = new Set<ArtistRef>();
  const out: ArtistLink[] = [];
  for (const artist of artists) {
    if (artist.ref === here?.artistRef || seen.has(artist.ref)) continue;
    seen.add(artist.ref);
    out.push(artist);
    if (out.length === 3) break;
  }
  return out;
}
