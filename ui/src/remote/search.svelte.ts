import type { SearchHits, SearchKind, SearchResults, TopHit } from "../lib/api";
import { fold, pickTopHit, searchCorrecting } from "../lib/searchHits";
import type { RemoteApi } from "./api";
import {
  albumTile,
  artistTile,
  fromSummary,
  fromTrack,
  localAlbumTile,
  localArtistTile,
  playlistTile,
  type RowTrack,
  type Tile,
} from "./convert";
import { keep, readKept } from "./kept";
import type { Source, Sources } from "./sources.svelte";

export type { SearchKind };
export const KINDS = ["tracks", "albums", "artists", "playlists"] as const satisfies readonly SearchKind[];

/// The best match: a song, or something with a page of its own.
export type Best = { kind: "track"; row: RowTrack } | { kind: "album" | "artist" | "playlist"; tile: Tile };

/// What a source has for a search, in the phone's own rows and tiles.
export interface Found {
  tracks: RowTrack[];
  albums: Tile[];
  artists: Tile[];
  playlists: Tile[];
  best: Best | null;
  /// What the answer is for, when that is not what was typed.
  corrected: string | null;
}

function bestOf(top: TopHit | null): Best | null {
  switch (top?.kind) {
    case "track":
      return { kind: "track", row: fromTrack(top.item) };
    case "album":
      return { kind: "album", tile: albumTile(top.item) };
    case "artist":
      return { kind: "artist", tile: artistTile(top.item) };
    case "playlist":
      return { kind: "playlist", tile: playlistTile(top.item) };
    default:
      return null;
  }
}

export function fromTidal(results: SearchResults, asked: string, query: string): Found {
  return {
    tracks: results.tracks.items.map(fromTrack),
    albums: results.albums.items.map(albumTile),
    artists: results.artists.items.map(artistTile),
    playlists: results.playlists.items.map(playlistTile),
    best: bestOf(pickTopHit(results, query)),
    corrected: query === asked ? null : query,
  };
}

/// The PC's own index names no best match. An artist or an album whose name is what was typed is one; a guess would
/// be worse than none.
export function fromLocal(hits: SearchHits, asked: string): Found {
  const wanted = fold(hits.corrected ?? asked);
  const artist = hits.artists.find((it) => fold(it.name) === wanted);
  const album = hits.albums.find((it) => fold(it.title) === wanted);
  return {
    tracks: hits.tracks.map(fromSummary),
    albums: hits.albums.map(localAlbumTile),
    artists: hits.artists.map(localArtistTile),
    playlists: [],
    best: artist
      ? { kind: "artist", tile: localArtistTile(artist) }
      : album
        ? { kind: "album", tile: localAlbumTile(album) }
        : null,
    corrected: hits.corrected ?? null,
  };
}

export const kindsIn = (found: Found): SearchKind[] => KINDS.filter((kind) => found[kind].length > 0);

const RECENT_KEY = "oxi.searches";
const QUERY_KEY = "oxi.search";
const SOURCE_KEY = "oxi.searchIn";
const RECENT_MAX = 8;
/// How long the typing rests before the PC is asked.
const REST_MS = 350;
const LOCAL_LIMIT = 50;

/// Explore's search (RM2-D24): the bar over the small player writes it and the page under it shows it.
export class Search {
  query = $state(sessionStorage.getItem(QUERY_KEY) ?? "");
  found = $state.raw<Found | null>(null);
  error = $state("");
  busy = $state(false);
  /// Only this kind is shown.
  kind = $state<SearchKind | null>(null);
  recent = $state.raw<readonly string[]>([]);
  /// Which way the last change of source went, for the way its results come in.
  way = $state<1 | -1>(1);

  private wanted = $state<Source>(sessionStorage.getItem(SOURCE_KEY) === "local" ? "local" : "tidal");
  readonly source = $derived.by(() => this.sources.pick(this.wanted));
  readonly asking = $derived(this.query.trim() !== "");

  /// Each source's last answer, so that going over to the other and back asks nothing.
  private readonly answers = new Map<Source, { query: string; found: Found }>();
  private token = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly api: Pick<RemoteApi, "search" | "searchLocal">,
    private readonly sources: Pick<Sources, "pick" | "both">,
  ) {
    const kept = readKept(RECENT_KEY);
    if (Array.isArray(kept)) this.recent = kept.filter((it) => typeof it === "string").slice(0, RECENT_MAX);
  }

  type(text: string) {
    if (text === this.query) return;
    this.query = text;
    sessionStorage.setItem(QUERY_KEY, text);
    this.look(REST_MS);
  }

  /// One of the last searches, or the same again: without waiting.
  run(text: string) {
    this.query = text;
    sessionStorage.setItem(QUERY_KEY, text);
    this.look(0);
  }

  /// The page looks again when the source has changed, whoever changed it.
  use(source: Source, way: 1 | -1 = source === "local" ? 1 : -1) {
    this.way = way;
    this.wanted = source;
    sessionStorage.setItem(SOURCE_KEY, source);
  }

  other(): Source {
    return this.source === "tidal" ? "local" : "tidal";
  }

  /// Shows what is known for the query and the source as they are now, and asks for what is not.
  look(rest = 0) {
    // Each query (an empty one too) retires the replies still in flight.
    const mine = ++this.token;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.error = "";
    this.busy = false;
    const [source, query] = [this.source, this.query.trim()];
    const known = this.answers.get(source);
    if (!query || known?.query === query) {
      this.show(query ? known!.found : null);
      return;
    }
    // While the typing goes on the last answer stays; another source's would be wrong.
    if (rest === 0) this.found = null;
    this.busy = true;
    const ask = async () => {
      try {
        const found = await this.ask(source, query);
        this.answers.set(source, { query, found });
        if (mine === this.token) this.show(found);
      } catch (e) {
        if (mine === this.token) this.error = e instanceof Error ? e.message : String(e);
      } finally {
        if (mine === this.token) this.busy = false;
      }
    };
    if (rest > 0) this.timer = setTimeout(() => void ask(), rest);
    else void ask();
  }

  private show(found: Found | null) {
    this.found = found;
    if (!found || (this.kind && found[this.kind].length === 0)) this.kind = null;
  }

  private async ask(source: Source, query: string): Promise<Found> {
    if (source === "local") return fromLocal(await this.api.searchLocal(query, LOCAL_LIMIT), query);
    const { results, query: answered } = await searchCorrecting(this.api.search, query);
    return fromTidal(results, query, answered);
  }

  /// A search that led somewhere: sent off with the keyboard's key, or one of its results was used.
  remember() {
    const query = this.query.trim();
    if (query) this.keepRecent([query, ...this.recent.filter((it) => fold(it) !== fold(query))]);
  }

  forget(query: string) {
    this.keepRecent(this.recent.filter((it) => it !== query));
  }

  private keepRecent(list: readonly string[]) {
    this.recent = list.slice(0, RECENT_MAX);
    keep(RECENT_KEY, this.recent);
  }
}
