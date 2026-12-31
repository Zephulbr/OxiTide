import type { Tile } from "./convert";
import { FILTER_MIN, findTiles } from "./filter";
import type { Findable } from "./keys.svelte";

/// A page's tiles, and what the search at the bottom leaves of them (`SongList`, for grids).
export class TileList implements Findable {
  query = $state("");

  readonly tiles = $derived.by(() => this.tilesOf());
  readonly long = $derived.by(() => this.query !== "" || this.tiles.length >= FILTER_MIN);
  readonly found = $derived.by(() => findTiles(this.tiles, this.query, { subtitle: this.subtitleOf() }));

  /// `subtitle` says whether the second line is content to look in (an album's artists) or a kind (*Artist*).
  constructor(
    private readonly tilesOf: () => Tile[],
    private readonly labelOf: () => string,
    private readonly subtitleOf: () => boolean = () => true,
  ) {}

  get label(): string {
    return this.labelOf();
  }
}