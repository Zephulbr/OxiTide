import type { AlbumSummary, ArtistLink, ArtistSummary, PageItem } from "./api";
import type { CardTarget } from "./cardActions";
import { isRecord, isSingle, pageTrackRef, shapeForItemType, type CardShape } from "./media";
import { routeForPageItem, type Route } from "./nav.svelte";
import { artRefFromLegacy, tidalArtistLinks, type ArtRef, type TrackRef } from "./refs";

/// A card as the shared card component shows it (V2-D41, V2-D20): the
/// silhouette, the text, the art, the artists, and what the card opens or
/// plays. A TIDAL page item converts once, through `cardRowFromPageItem`.
export interface CardRow {
  shape: CardShape;
  title: string;
  subtitle: string | null;
  /// The cover, as `Cover` takes it: covers go through `coverUrl`.
  art: ArtRef | null;
  artists: ArtistLink[];
  /// An album or EP, drawn with a square sleeve.
  record: boolean;
  /// A single, which the line under the title names.
  single: boolean;
  /// The item's id as its source gives it: a playlist's uuid, which its collage
  /// tiles are keyed by.
  id: string;
  /// Where the card's own click leads; prefetched on hover.
  route: Route | null;
  /// The collection the card plays and opens (album, playlist or mix).
  target: CardTarget | null;
  /// The track a track card plays and drags.
  track: TrackRef | null;
}

function targetOf(route: Route | null, title: string): CardTarget | null {
  if (route?.name === "album") return { kind: "album", id: route.id, title };
  if (route?.name === "playlist") return { kind: "playlist", id: route.id, title };
  if (route?.name === "mix") return { kind: "mix", id: route.id, title };
  return null;
}

/// An album summary (a search row, a library album) as a card. Its id is its
/// ref. The summary carries no release type, so the album is neither drawn
/// as a square sleeve nor named a single.
export function albumCardFromSummary(album: AlbumSummary): CardRow {
  return {
    shape: "album",
    title: album.title,
    subtitle: album.artist,
    art: album.art ?? null,
    artists: album.artists ?? [],
    record: false,
    single: false,
    id: album.album,
    route: { name: "album", id: album.album },
    target: { kind: "album", id: album.album, title: album.title },
    track: null,
  };
}

/// An artist summary as a card. Its id is its ref; an artist card has no
/// collection to play.
export function artistCardFromSummary(artist: ArtistSummary): CardRow {
  return {
    shape: "artist",
    title: artist.name,
    subtitle: null,
    art: artist.art ?? null,
    artists: [],
    record: false,
    single: false,
    id: artist.artist,
    route: { name: "artist", id: artist.artist },
    target: null,
    track: null,
  };
}

/// One TIDAL page item (a feed, search or collection card) as a card row.
export function cardRowFromPageItem(item: PageItem): CardRow {
  const route = routeForPageItem(item);
  return {
    shape: shapeForItemType(item.item_type),
    title: item.title,
    subtitle: item.subtitle ?? null,
    art: artRefFromLegacy(item.artwork),
    artists: tidalArtistLinks(item.artist_refs ?? []),
    record: isRecord(item),
    single: isSingle(item),
    id: item.id,
    route,
    target: targetOf(route, item.title),
    track: pageTrackRef(item),
  };
}
