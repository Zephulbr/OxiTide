import type { AlbumQuery } from "../lib/api";
import type { RemoteApi } from "./api";
import { albumTile, artistTile, collectionTile, oxitideTile, type Tile } from "./convert";
import { keep, readKept } from "./kept";
import type { Source, Sources } from "./sources.svelte";

/// What the Library shows under its keys (RM2-D25). The phone keeps the choice.

export type Shelf = "playlists" | "albums" | "artists";
export type Sort = "recent" | "name" | "artist";

export const SHELVES: Record<Source, readonly Shelf[]> = {
  tidal: ["playlists", "albums", "artists"],
  local: ["playlists", "albums", "artists"],
};
export const SORTS: Record<Shelf, readonly Sort[]> = {
  playlists: ["recent", "name"],
  albums: ["recent", "name", "artist"],
  artists: ["recent", "name"],
};

const KEY = "oxi.library";

/// A tile, and when it was hearted where TIDAL says so.
export type Dated = Tile & { added?: string };

export class LibraryChoice {
  private wanted = $state<Source>("tidal");
  private shelves = $state<Record<Source, Shelf>>({ tidal: "playlists", local: "albums" });
  private sorts = $state<Record<Shelf, Sort>>({ playlists: "recent", albums: "recent", artists: "recent" });

  readonly source = $derived.by(() => this.sources.pick(this.wanted));
  readonly shelf = $derived(this.shelves[this.source]);
  readonly sort = $derived(this.sorts[this.shelf]);
  /// The same as the PC's index takes it.
  readonly albumOrder = $derived.by<Pick<AlbumQuery, "sort" | "direction">>(() =>
    this.sorts.albums === "recent"
      ? { sort: "recently_added", direction: "descending" }
      : { sort: this.sorts.albums === "name" ? "title" : "artist", direction: "ascending" },
  );

  constructor(private readonly sources: Pick<Sources, "pick">) {
    const kept = readKept(KEY) as { source?: unknown; shelves?: Record<string, unknown>; sorts?: Record<string, unknown> } | null;
    if (kept?.source === "local") this.wanted = "local";
    for (const source of ["tidal", "local"] as const) {
      const shelf = SHELVES[source].find((it) => it === kept?.shelves?.[source]);
      if (shelf) this.shelves[source] = shelf;
    }
    for (const shelf of SHELVES.tidal) {
      const sort = SORTS[shelf].find((it) => it === kept?.sorts?.[shelf]);
      if (sort) this.sorts[shelf] = sort;
    }
  }

  use(source: Source) {
    this.wanted = source;
    this.save();
  }

  show(shelf: Shelf) {
    this.shelves[this.source] = shelf;
    this.save();
  }

  sortBy(sort: Sort) {
    this.sorts[this.shelf] = sort;
    this.save();
  }

  private save() {
    keep(KEY, { source: this.wanted, shelves: this.shelves, sorts: this.sorts });
  }

  /// TIDAL's shelves come whole, so the phone sorts them itself. They come newest first.
  sorted(tiles: Dated[], locale: string): Dated[] {
    const by = new Intl.Collator(locale, { numeric: true, sensitivity: "base" });
    const folders = (a: Tile, b: Tile) => Number(b.folder ?? false) - Number(a.folder ?? false);
    switch (this.sort) {
      case "recent":
        // Stable: what has no date stays where it was.
        return [...tiles].sort((a, b) => (a.added && b.added ? b.added.localeCompare(a.added) : 0));
      case "name":
        return [...tiles].sort((a, b) => folders(a, b) || by.compare(a.title, b.title));
      case "artist":
        return [...tiles].sort((a, b) => by.compare(a.subtitle, b.subtitle) || by.compare(a.title, b.title));
    }
  }
}

/// OxiTide's own playlists (RM2-D26), the one that changed last first.
export async function ownPlaylists(api: Pick<RemoteApi, "oxitidePlaylists">): Promise<Tile[]> {
  const own = await api.oxitidePlaylists();
  return [...own].sort((a, b) => b.updated_at - a.updated_at).map(oxitideTile);
}

export async function tidalShelf(
  api: Pick<RemoteApi, "getCollectionItems" | "getFavoriteAlbums" | "getFavoriteArtists" | "oxitidePlaylists">,
  shelf: Shelf,
): Promise<Dated[]> {
  switch (shelf) {
    case "playlists": {
      // OxiTide's hold songs from both sides, so they are on both. Here they come first, as on the PC, and a PC that
      // cannot read them still has TIDAL's.
      const [own, tidal] = await Promise.all([ownPlaylists(api).catch(() => []), api.getCollectionItems("root")]);
      return [...own, ...tidal.map(collectionTile)];
    }
    case "albums":
      return (await api.getFavoriteAlbums()).map((album) => ({ ...albumTile(album), added: album.dateAdded ?? undefined }));
    case "artists":
      return (await api.getFavoriteArtists()).map(artistTile);
  }
}
