import { api, type Album } from "./api";
import { LOCAL_SOURCE } from "./localLibrary";
import { playLocalRows } from "./localPlayback";
import type { Route } from "./nav.svelte";
import type { PlayFrom } from "./playSource.svelte";
import { isLocalRef, tidalDtoRef, tidalId, type ArtistRef, type ArtRef } from "./refs";
import { trackRows, type TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";

/// The Artists page's panel (name order): what it shows for the artist under the
/// pointer, loaded when the pointer rests on a row and kept in a small cache of its
/// own, so a sweep down the list never pushes the pages' data out of `viewCache`.

/// One album in the panel: its cover uncropped, title, year and track count, and its page.
export interface SpotAlbum {
  key: string;
  title: string;
  art: ArtRef | string | null;
  year: number | null;
  tracks: number | null;
  route: Route;
}

export interface Spotlight {
  /// Local's totals; TIDAL's lists carry none.
  counts: { albums: number; tracks: number } | null;
  albums: SpotAlbum[];
  /// "top": TIDAL's top tracks, what the artist page plays; "played": the user's
  /// most played, from the play history (Local).
  tracksKind: "top" | "played";
  tracks: TrackRow[];
  /// Plays per track, for "played".
  plays: number[];
}

/// The albums the panel shows (two rows of two) and the tracks it lists.
export const SPOT_ALBUMS = 4;
export const SPOT_TRACKS = 3;
/// TIDAL's top tracks the panel's Play plays, as the artist page does.
const TIDAL_TOP = 20;

const MAX_ENTRIES = 40;
const FRESH_MS = 60_000;

interface Entry {
  at: number;
  value?: Spotlight;
  request?: Promise<Spotlight>;
}
const cache = new Map<string, Entry>();

function touch(key: string, entry: Entry) {
  cache.delete(key);
  cache.set(key, entry);
  while (cache.size > MAX_ENTRIES) cache.delete(cache.keys().next().value as string);
}

/// What the panel has for `artist` without waiting, if it has been loaded lately.
export function peekSpotlight(artist: ArtistRef): Spotlight | undefined {
  const entry = cache.get(artist);
  return entry && Date.now() - entry.at < FRESH_MS ? entry.value : undefined;
}

/// The panel's data for `artist`: a recent answer, the running request, or a new one.
/// A failed load is forgotten, so the next rest asks again.
export function loadSpotlight(artist: ArtistRef): Promise<Spotlight> {
  const entry = cache.get(artist);
  if (entry?.request) return entry.request;
  if (entry?.value && Date.now() - entry.at < FRESH_MS) return Promise.resolve(entry.value);
  const request = fetchSpotlight(artist).then(
    (value) => {
      touch(artist, { at: Date.now(), value });
      return value;
    },
    (error: unknown) => {
      if (cache.get(artist)?.request === request) cache.delete(artist);
      throw error;
    },
  );
  touch(artist, { at: Date.now(), value: entry?.value, request });
  return request;
}

/// Forget every panel answer (tests, and after the library changed).
export function clearSpotlights() {
  cache.clear();
}

function fetchSpotlight(artist: ArtistRef): Promise<Spotlight> {
  const id = tidalId(artist);
  if (id !== null) return tidalSpotlight(id);
  if (isLocalRef(artist)) return localSpotlight(artist);
  return Promise.reject(new Error(`no panel for ${artist}`));
}

function yearOf(date: string | null | undefined): number | null {
  const year = date ? Number.parseInt(date.slice(0, 4), 10) : Number.NaN;
  return Number.isFinite(year) ? year : null;
}

function tidalAlbum(album: Album): SpotAlbum {
  const ref = tidalDtoRef(album.id);
  return {
    key: ref,
    title: album.title,
    art: album.cover ?? null,
    year: yearOf(album.releaseDate),
    tracks: album.numberOfTracks,
    route: { name: "album", id: ref },
  };
}

/// One of each album: TIDAL lists an album once per version (stereo and Dolby Atmos, a
/// clean edit), the same title and year, and the panel has room for four.
function distinctAlbums(albums: readonly Album[]): Album[] {
  const seen = new Set<string>();
  return albums.filter((album) => {
    const key = `${album.title.trim().toLowerCase()}|${yearOf(album.releaseDate) ?? ""}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

async function tidalSpotlight(id: number): Promise<Spotlight> {
  const [top, albums] = await Promise.all([
    api.getArtistTopTracks(id, TIDAL_TOP),
    // Twice the room, so versions of one album never leave the panel short.
    api.getArtistAlbums(id, "albums", SPOT_ALBUMS * 2, 0),
  ]);
  return {
    counts: null,
    albums: distinctAlbums(albums).slice(0, SPOT_ALBUMS).map(tidalAlbum),
    tracksKind: "top",
    tracks: trackRows(top),
    plays: [],
  };
}

async function localSpotlight(artist: ArtistRef): Promise<Spotlight> {
  const [detail, total, played] = await Promise.all([
    api.libraryArtist(artist),
    api.libraryTracks(LOCAL_SOURCE, {
      sort: "album",
      direction: "ascending",
      artist,
      page: { offset: 0, limit: 1 },
    }),
    // The history is extra: without it the panel still has the albums.
    api.getArtistTopPlays(artist, SPOT_TRACKS).catch(() => []),
  ]);
  // A played track no longer in the library drops out.
  const found = played.length > 0 ? await api.getTrackSummaries(played.map((play) => play.track_id)).catch(() => []) : [];
  const tracks: TrackRow[] = [];
  const plays: number[] = [];
  played.forEach((play, i) => {
    const summary = found[i];
    if (summary) {
      tracks.push(summary);
      plays.push(play.plays);
    }
  });
  return {
    counts: { albums: detail.albums.length, tracks: total.total },
    albums: detail.albums.slice(0, SPOT_ALBUMS).map((album) => ({
      key: album.album,
      title: album.title,
      art: album.art ?? null,
      year: album.year ?? null,
      tracks: album.track_count ?? null,
      route: { name: "album", id: album.album },
    })),
    tracksKind: "played",
    tracks,
    plays,
  };
}

/// Every Local track of an artist, in album order, a page at a time.
async function allLocalTracks(artist: ArtistRef): Promise<TrackRow[]> {
  const rows: TrackRow[] = [];
  for (;;) {
    const page = await api.libraryTracks(LOCAL_SOURCE, {
      sort: "album",
      direction: "ascending",
      artist,
      page: { offset: rows.length, limit: 200 },
    });
    rows.push(...page.items);
    if (page.items.length === 0 || rows.length >= page.total) return rows;
  }
}

/// The panel's Play and Shuffle, and a click on one of its tracks: TIDAL plays the
/// artist's top tracks, as the artist page does; Local plays every track of the artist
/// in album order, from the track clicked.
export async function playSpotlight(
  artist: { ref: ArtistRef; name: string },
  spot: Spotlight,
  toasts: Toasts,
  options: { shuffle?: boolean; track?: number } = {},
): Promise<void> {
  const origin: PlayFrom = { kind: "artist", name: artist.name, route: { name: "artist", id: artist.ref } };
  if (spot.tracksKind === "top") {
    if (spot.tracks.length === 0) return;
    playLocalRows(origin, spot.tracks, options.track ?? 0, toasts, options.shuffle);
    return;
  }
  const rows = await allLocalTracks(artist.ref);
  if (rows.length === 0) return;
  const clicked = options.track === undefined ? undefined : spot.tracks[options.track]?.track;
  const start = clicked === undefined ? 0 : Math.max(0, rows.findIndex((row) => row.track === clicked));
  playLocalRows(origin, rows, start, toasts, options.shuffle);
}
