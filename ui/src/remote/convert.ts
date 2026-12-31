import type {
  Album,
  AlbumSummary,
  Artist,
  ArtistSummary,
  CollectionEntry,
  HistoryEntry,
  LocalMixShelf,
  Mix,
  OxitidePlaylist,
  PageItem,
  PageTrackInput,
  Playlist,
  QueueItem,
  Track,
  TrackRef,
  TrackSummary,
} from "../lib/api";
import { artistArt, coverUrl, type CoverSize } from "../lib/artwork";
import { isPlayableTrack, pageTrackInput } from "../lib/media";
import { artRefFromLegacy, LOCAL_SOURCE, parseRef, tidalArtistLinks, tidalDtoRef, tidalId, type ArtRef } from "../lib/refs";
import type { RemoteRoute } from "./routes";
import { localRoute, oxitideRoute, refRoute, routeForItem } from "./routes";
import { t } from "./i18n.svelte";
import { mixTitle } from "./mixTitle";

/// One track row, whatever the source (catalogue, feed, history, queue). The
/// shared id is a ref (V2-D20); the TIDAL-only row actions convert it with
/// `tidalId` and are left out for another source.
export interface RowTrack {
  trackId: TrackRef;
  title: string;
  artist: string;
  album: string;
  cover: ArtRef | null;
  duration: number;
  explicit: boolean;
  artistId: number | null;
  albumId: number | null;
  /// Feed rows carry partial metadata; play them through their own payload.
  input?: PageTrackInput;
  /// Where "Go to album" / "Go to artist" lead for a row whose source has no numeric
  /// ids (Local). When set, they win over `albumId` / `artistId`.
  albumRoute?: RemoteRoute | null;
  artistRoute?: RemoteRoute | null;
  /// False for a Local track whose drive is not connected: it shows dimmed and
  /// is left out of what plays. Absent means playable.
  available?: boolean;
  /// The refs behind its names. They go with it into the queue and into a playlist, so its names are links there too.
  links?: Pick<QueueItem, "artist_refs" | "album_id">;
}

/// A Local track as the shared library reads give it (`TrackSummary`).
export function fromSummary(summary: TrackSummary): RowTrack {
  const artist = summary.artists?.[0];
  return {
    trackId: summary.track,
    title: summary.title,
    artist: summary.artist,
    album: summary.album ?? "",
    cover: summary.art ?? null,
    duration: summary.duration_secs,
    explicit: summary.explicit === true,
    artistId: null,
    albumId: null,
    albumRoute: summary.album_ref ? localRoute("album", summary.album_ref) : null,
    artistRoute: artist ? localRoute("artist", artist.ref) : null,
    available: summary.available,
    links: { artist_refs: summary.artists, album_id: summary.album_ref },
  };
}

export function fromTrack(t: Track): RowTrack {
  return {
    trackId: tidalDtoRef(t.id),
    title: t.title,
    artist: t.artists.map((a) => a.name).join(", "),
    album: t.album?.title ?? "",
    cover: artRefFromLegacy(t.album?.cover),
    duration: t.duration,
    explicit: t.explicit,
    artistId: t.artists[0]?.id ?? null,
    albumId: t.album?.id ?? null,
    links: { artist_refs: tidalArtistLinks(t.artists), album_id: t.album ? tidalDtoRef(t.album.id) : undefined },
  };
}

export function fromPageItem(item: PageItem): RowTrack {
  return {
    trackId: tidalDtoRef(Number(item.id)),
    title: item.title,
    artist: item.artists?.join(", ") || item.subtitle || "",
    album: item.album_title ?? "",
    cover: artRefFromLegacy(item.artwork),
    duration: item.duration ?? 0,
    explicit: item.explicit ?? false,
    artistId: null,
    albumId: null,
    input: pageTrackInput(item),
  };
}

export function fromHistory(entry: HistoryEntry): RowTrack {
  return {
    trackId: entry.track_id,
    title: entry.title,
    artist: entry.artist,
    album: entry.album,
    cover: entry.cover ?? null,
    duration: entry.duration_secs,
    explicit: false,
    artistId: null,
    albumId: null,
  };
}

/// A row of the queue, or of one of OxiTide's playlists, which keeps songs in the same form.
export function fromQueueItem(item: QueueItem): RowTrack {
  const { artist_refs, album_id } = item;
  return {
    trackId: item.track_id,
    title: item.title,
    artist: item.artist,
    album: item.album,
    cover: item.cover ?? null,
    duration: item.duration_secs,
    explicit: false,
    artistId: null,
    albumId: null,
    albumRoute: album_id ? refRoute("album", album_id) : null,
    artistRoute: artist_refs?.[0] ? refRoute("artist", artist_refs[0].ref) : null,
    links: { artist_refs, album_id },
  };
}

/// The `play_page_items` payload: complete metadata skips the per-track
/// lookup on the PC. TIDAL's own input type, so a non-TIDAL ref is null and
/// the caller cannot play that row.
export function toPageInput(row: RowTrack): PageTrackInput | null {
  if (row.input) return row.input;
  const id = tidalId(row.trackId);
  if (id === null) return null;
  return {
    id,
    title: row.title || null,
    artists: row.artist ? [row.artist] : null,
    album: row.album || null,
    duration: row.duration || null,
    cover: row.cover,
    explicit: row.explicit,
  };
}

export function toQueueItem(row: RowTrack): QueueItem {
  return {
    track_id: row.trackId,
    title: row.title,
    artist: row.artist,
    album: row.album,
    duration_secs: row.duration,
    cover: row.cover,
    ...row.links,
  };
}

/// The id of a Local cover in the form the scanner writes: `a` and 26 base32 characters
/// (`local_art::valid_id` on the PC). Anything else is no cover.
const LOCAL_ART_ID = /^a[a-z2-7]{26}$/;

/// A Local cover on the phone (V2-D30): the PC's `/api/art/<hash>` route, behind the
/// pairing cookie, at one of the thumbnail steps (`CoverSize`). The URL carries the
/// content hash and a size, never a path.
export function localCoverUrl(id: string, size: CoverSize): string {
  return LOCAL_ART_ID.test(id) ? `/api/art/${id}?s=${size}` : "";
}

/// A remote cover (an `ArtRef` or a TIDAL DTO's bare uuid/url) as an image URL.
/// TIDAL's forms are `coverUrl`'s; a `local:` ref is the PC's art route. The
/// desktop's `coverUrl` is left alone: the phone has no `oxiart` protocol.
/// The default 320 exists for album covers and for both artist-picture
/// families (lib/artwork.ts), so a tile can take either.
export function art(cover: string | null | undefined, size: CoverSize = 320): string {
  if (!cover) return "";
  const ref = parseRef(cover);
  if (ref?.source === LOCAL_SOURCE) return localCoverUrl(ref.id, size);
  return coverUrl(cover, size);
}

/// An artist's picture, else TIDAL's album cover fallback, at hero size.
export function artistImage(artist: Artist): string {
  const { uuid, size } = artistArt(artist);
  return art(artRefFromLegacy(uuid), size);
}

/// A shelf tile.
export interface Tile {
  key: string;
  title: string;
  subtitle: string;
  image: string;
  round: boolean;
  route: RemoteRoute | null;
  /// A promotion linking out: a `https://tidal.com/...` page (validated in Rust)
  /// for the phone's browser.
  url?: string | null;
  /// A playable feed track (no route): tapping plays it.
  track: RowTrack | null;
  /// A folder of playlists: it has no picture.
  folder?: boolean;
}

export function tileForItem(item: PageItem, index: number): Tile {
  const type = item.item_type.toUpperCase();
  const round = type.includes("ARTIST");
  return {
    key: `${item.item_type}-${item.id || index}`,
    title: item.title,
    subtitle: item.subtitle ?? "",
    image: art(artRefFromLegacy(item.artwork)),
    round,
    route: routeForItem(item),
    url: item.url,
    track: isPlayableTrack(item) ? fromPageItem(item) : null,
  };
}

export function albumTile(album: Album): Tile {
  const year = album.releaseDate?.slice(0, 4) ?? "";
  return {
    key: `album-${album.id}`,
    title: album.title,
    subtitle: [album.artists.map((a) => a.name).join(", "), year].filter(Boolean).join(" · "),
    image: art(artRefFromLegacy(album.cover)),
    round: false,
    route: { name: "album", id: album.id },
    track: null,
  };
}

export function artistTile(artist: Artist): Tile {
  return {
    key: `artist-${artist.id}`,
    title: artist.name,
    subtitle: t("kind.artist"),
    image: art(artRefFromLegacy(artist.picture ?? artist.cover_fallback)),
    round: true,
    route: { name: "artist", id: artist.id },
    track: null,
  };
}

export function playlistTile(playlist: Playlist): Tile {
  return {
    key: `playlist-${playlist.uuid}`,
    title: playlist.title,
    subtitle: t("common.trackCount", { count: playlist.numberOfTracks }),
    image: art(artRefFromLegacy(playlist.squareImage ?? playlist.image)),
    round: false,
    route: { name: "playlist", id: playlist.uuid },
    track: null,
  };
}

/// One of OxiTide's own playlists: it has no picture of its own, so its first song's cover.
export function oxitideTile(playlist: OxitidePlaylist): Tile {
  return {
    key: playlist.id,
    title: playlist.name,
    subtitle: ["OxiTide", t("common.trackCount", { count: playlist.count })].join(" · "),
    image: art(playlist.covers[0]),
    round: false,
    route: oxitideRoute(playlist.id),
    track: null,
  };
}

/// A playlist or a folder of the TIDAL collection.
export function collectionTile(entry: CollectionEntry): Tile {
  if (entry.kind === "playlist") return playlistTile(entry);
  return {
    key: `folder-${entry.id}`,
    title: entry.name,
    subtitle: t("common.itemCount", { count: entry.totalNumberOfItems }),
    image: "",
    round: false,
    route: { name: "playlists", folder: entry.id },
    track: null,
    folder: true,
  };
}

/// A Local album's tile: its cover through the PC's art route, its page by ref.
export function localAlbumTile(album: AlbumSummary): Tile {
  return {
    key: `local-album-${album.album}`,
    title: album.title,
    subtitle: [album.artist, album.year].filter(Boolean).join(" · "),
    image: art(album.art, 320),
    round: false,
    route: localRoute("album", album.album),
    track: null,
  };
}

export function localArtistTile(artist: ArtistSummary): Tile {
  return {
    key: `local-artist-${artist.artist}`,
    title: artist.name,
    subtitle: t("kind.artist"),
    image: art(artist.art, 320),
    round: true,
    route: localRoute("artist", artist.artist),
    track: null,
  };
}

/// One of Local's mixes as a tile: its first cover (the phone shows one, not the
/// desktop's mosaic), its title in the phone's words and its track count.
export function localMixTile(mix: LocalMixShelf): Tile {
  return {
    key: `local-mix-${mix.id}`,
    title: mixTitle(mix),
    subtitle: t("common.trackCount", { count: mix.track_count }),
    image: art(mix.covers[0], 320),
    round: false,
    route: { name: "local-mix", id: mix.id },
    track: null,
  };
}

export function mixTile(mix: Mix): Tile {
  return {
    key: `mix-${mix.id}`,
    title: mix.title,
    subtitle: mix.subTitle ?? t("kind.mix"),
    image: art(artRefFromLegacy(mix.image)),
    round: false,
    route: { name: "mix", id: mix.id },
    track: null,
  };
}
