import type { Quality, QueueItem, Track, TrackSummary } from "./api";
import { artRefFromLegacy, tidalArtistLinks, tidalDtoRef } from "./refs";

/// A track as the shared track table shows it: core's `TrackSummary`, plus the
/// extras a source may carry (V2-D18, V2-D41). A row without an extra leaves
/// that column blank and sorts it last. The extras are the only place a source's
/// own fields reach a shared component.
export type TrackRow = TrackSummary & {
  /// The quality sort rank; higher is better.
  quality_rank?: number;
  /// When the track joined its list, as the source wrote it.
  added?: string;
  /// The source's popularity, 0–100.
  popularity?: number;
  /// The album's release date (`YYYY-MM-DD`) when the source embeds it. Otherwise
  /// the sort's release-date lookup, keyed by `album_ref`, supplies it.
  released?: string;
  /// The album's order within its source, so one album's tracks stay together
  /// when the Album sort ties (TIDAL: the album's numeric id).
  album_order?: number;
};

const QUALITY_RANK: Record<string, number> = {
  LOW: 0,
  HIGH: 1,
  LOSSLESS: 2,
  HI_RES: 3,
  HI_RES_LOSSLESS: 3,
};

/// TIDAL's quality rank: the HiRes tag outranks the tier name.
function tidalQualityRank(track: Track): number | undefined {
  if (track.mediaMetadata?.tags.includes("HIRES_LOSSLESS")) return 3;
  return track.audioQuality ? QUALITY_RANK[track.audioQuality] : undefined;
}

/// The best tier TIDAL's catalogue offers a track (UP-D3), as the backend's
/// `Track::catalogue_tier` reads it: the `HIRES_LOSSLESS` tag wins, because TIDAL
/// sends `audioQuality: "LOSSLESS"` for hi-res tracks and tags them.
export function catalogueTier(track: Pick<Track, "audioQuality" | "mediaMetadata">): Quality | undefined {
  if (track.mediaMetadata?.tags.includes("HIRES_LOSSLESS")) return "max";
  switch (track.audioQuality) {
    case "HI_RES_LOSSLESS":
    case "HI_RES":
      return "max";
    case "LOSSLESS":
      return "lossless";
    case "HIGH":
      return "high";
    case "LOW":
      return "low";
    default:
      return undefined;
  }
}

/// One TIDAL track DTO as a row. Views use `trackRows`, which calls this once
/// per DTO.
export function trackRowFromTidal(track: Track): TrackRow {
  const album = track.album;
  return {
    track: tidalDtoRef(track.id),
    title: track.title,
    artist: track.artists.map((artist) => artist.name).join(", "),
    artists: tidalArtistLinks(track.artists),
    album: album?.title,
    album_ref: album ? tidalDtoRef(album.id) : undefined,
    duration_secs: track.duration,
    art: artRefFromLegacy(album?.cover) ?? undefined,
    track_number: track.trackNumber,
    disc_number: track.volumeNumber,
    explicit: track.explicit,
    available: true,
    quality: catalogueTier(track),
    quality_rank: tidalQualityRank(track),
    added: track.dateAdded,
    popularity: track.popularity,
    released: album?.releaseDate,
    album_order: album?.id,
  };
}

const rowByDto = new WeakMap<Track, TrackRow>();

/// The rows of a list of TIDAL tracks, in order. Each DTO converts once, and
/// the same DTO keeps the same row object, so a selection and the table's row
/// reuse hold while a paged list grows.
export function trackRows(tracks: readonly Track[]): TrackRow[] {
  return tracks.map((track) => {
    let row = rowByDto.get(track);
    if (row === undefined) {
      row = trackRowFromTidal(track);
      rowByDto.set(track, row);
    }
    return row;
  });
}

/// A queue item as a row, for the surfaces that take rows (the playlist picker, a
/// saved queue). It carries what the queue knows; its source is not asked, so the
/// row counts as available.
export function queueItemToRow(item: QueueItem): TrackRow {
  return {
    track: item.track_id,
    title: item.title,
    artist: item.artist,
    artists: item.artist_refs && item.artist_refs.length > 0 ? [...item.artist_refs] : undefined,
    album: item.album === "" ? undefined : item.album,
    album_ref: item.album_id ?? undefined,
    duration_secs: item.duration_secs,
    art: item.cover ?? undefined,
    available: true,
  };
}

/// A row as a queue item (the queue's own shape, V2-D20). For a TIDAL row this
/// is exactly `trackToQueueItem` of its DTO.
export function rowToQueueItem(row: TrackRow): QueueItem {
  return {
    track_id: row.track,
    title: row.title,
    artist: row.artist,
    album: row.album ?? "",
    duration_secs: row.duration_secs,
    cover: row.art ?? null,
    artist_refs: [...(row.artists ?? [])],
    album_id: row.album_ref ?? null,
  };
}
