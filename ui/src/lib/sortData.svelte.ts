import { SvelteMap } from "svelte/reactivity";
import { api } from "./api";
import { tidalDtoRef, tidalId, type AlbumRef } from "./refs";
import type { TrackRow } from "./rows";
import type { SortContext, SortKey } from "./trackSort";

/// Values the `plays` and `released` sort keys need beyond the row (multi-sort
/// spec §4). Reactive, app-wide, session-only: play counts come from local
/// history, release dates from the album-date store (disk-cached in Rust). A
/// row that carries its album's date already never asks for it here.
export interface SortData {
  readonly context: SortContext;
  /// Fetch what `keys` need for `tracks`. `fresh` re-reads play counts and
  /// retries albums whose lookup failed earlier (a sort being engaged).
  ensure(keys: readonly SortKey[], tracks: readonly TrackRow[], fresh?: boolean): Promise<void>;
}

type DataApi = Pick<typeof api, "getPlayCounts" | "getAlbumReleaseDates">;

export function createSortData(source: DataApi = api): SortData {
  const plays = new SvelteMap<string, number>();
  const releaseDates = new SvelteMap<AlbumRef, string | null>();
  /// Albums asked for this session without an answer (failed or offline);
  /// visible-row ensures skip them, a fresh ensure retries them.
  const attempted = new Set<AlbumRef>();
  const inFlight = new Set<AlbumRef>();
  const context: SortContext = { plays, releaseDates };

  async function ensurePlays(tracks: readonly TrackRow[], fresh: boolean) {
    const ids = [...new Set(tracks.map((track) => track.track))].filter(
      (id) => fresh || !plays.has(id),
    );
    if (ids.length === 0) return;
    try {
      for (const row of await source.getPlayCounts(ids)) plays.set(row.track_id, row.plays);
    } catch {
      // History unavailable: counts stay unknown and sort last.
    }
  }

  async function ensureReleaseDates(tracks: readonly TrackRow[], fresh: boolean) {
    // The lookup takes numeric album ids (TIDAL's); a ref it cannot read has no date to ask for.
    const wanted = new Map<number, AlbumRef>();
    for (const track of tracks) {
      const album = track.album_ref;
      if (album === undefined || track.released) continue;
      const id = tidalId(album);
      if (id === null) continue;
      if (releaseDates.has(album) || inFlight.has(album)) continue;
      if (!fresh && attempted.has(album)) continue;
      wanted.set(id, album);
    }
    if (wanted.size === 0) return;
    const ids = [...wanted.keys()];
    for (const album of wanted.values()) {
      inFlight.add(album);
      attempted.add(album);
    }
    try {
      for (const row of await source.getAlbumReleaseDates(ids)) {
        releaseDates.set(tidalDtoRef(row.album_id), row.release_date);
      }
    } catch {
      // Fail open: the dates stay unknown and those rows sort last.
    } finally {
      for (const album of wanted.values()) inFlight.delete(album);
    }
  }

  return {
    context,
    async ensure(keys, tracks, fresh = false) {
      const work: Promise<void>[] = [];
      if (keys.includes("plays")) work.push(ensurePlays(tracks, fresh));
      if (keys.includes("released")) work.push(ensureReleaseDates(tracks, fresh));
      await Promise.all(work);
    },
  };
}

export const sortData: SortData = createSortData();
