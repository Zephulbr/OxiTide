import type { GenreHit, SearchHits, SearchResults } from "./api";
import { albumCardFromSummary, artistCardFromSummary, cardRowFromPageItem, type CardRow } from "./cardRows";
import { trackRows, type TrackRow } from "./rows";
import { albumCard, artistCard, artistRow } from "./searchResults";

/// How many rows of each type a source's Top block shows: its best few. The
/// block keeps the whole answer, so a track played from it queues all of it.
export const TOP_SHOW = { tracks: 5, albums: 6, artists: 6 } as const;

/// The type a source's tab shows: all of them, or one type alone.
export type BlockKind = "all" | "tracks" | "albums" | "artists";

/// One source's rows on the search page. Every source's answer converts to
/// this, so the shared components take the same rows whichever source they show.
export interface SourceBlock {
  tracks: TrackRow[];
  albums: CardRow[];
  artists: CardRow[];
  /// Genres with the word in their name (Local's); each opens its songs.
  genres: GenreHit[];
  /// What the rows are for when it is not what was typed: TIDAL's correction, or the name in the
  /// library closest to it. Null when they answer the query itself.
  corrected: string | null;
}

/// TIDAL's own search answer (the TIDAL tab's, `api.search`) as a block. The
/// same conversions the TIDAL tab makes, so TIDAL's rows and cards match there.
export function tidalBlock(results: SearchResults, corrected: string | null = null): SourceBlock {
  return {
    tracks: trackRows(results.tracks.items),
    albums: results.albums.items.map((album) => cardRowFromPageItem(albumCard(album))),
    artists: artistRow(results.artists.items).map((artist) => cardRowFromPageItem(artistCard(artist))),
    genres: [],
    corrected,
  };
}

/// A source's answer from `search_source` (summaries) as a block. A track summary
/// is already a row; albums and artists go through the library's card builders.
export function sourceBlock(hits: SearchHits): SourceBlock {
  return {
    tracks: hits.tracks,
    albums: hits.albums.map(albumCardFromSummary),
    artists: hits.artists.map(artistCardFromSummary),
    genres: hits.genres,
    corrected: hits.corrected ?? null,
  };
}

/// The types a source's answer has rows for, in chip order.
export function sourceKinds(hits: SearchHits): ("tracks" | "albums" | "artists")[] {
  return (["tracks", "albums", "artists"] as const).filter((kind) => hits[kind].length > 0);
}

export function blockIsEmpty(block: SourceBlock): boolean {
  return (
    block.tracks.length === 0 && block.albums.length === 0 && block.artists.length === 0 && block.genres.length === 0
  );
}
