import type { Paged, TrackPage } from "../lib/api";
import { fromTrack, type RowTrack } from "./convert";

export const TRACK_PAGE = 100;
/// Local library grids: a screenful of covers or two per call.
export const LIBRARY_PAGE = 60;

/// Any `Paged<T>` read fetched page by page (the Local library's grids). The next
/// offset is what has arrived, and an empty page ends the list, so a library that
/// shrank under the reader cannot loop.
export class PagedItems<T> {
  items = $state<T[]>([]);
  total = $state(0);

  constructor(
    private readonly fetchPage: (offset: number, limit: number) => Promise<Paged<T>>,
    private readonly size = LIBRARY_PAGE,
  ) {}

  async first(): Promise<this> {
    const page = await this.fetchPage(0, this.size);
    this.items = page.items;
    this.total = page.total;
    return this;
  }

  more = async () => {
    const page = await this.fetchPage(this.items.length, this.size);
    this.items = [...this.items, ...page.items];
    this.total = page.items.length === 0 ? this.items.length : page.total;
  };
}

/// A track list fetched page by page (playlists, favorites), so a long list
/// never rides one response.
export class PagedTracks {
  rows = $state<RowTrack[]>([]);
  total = $state(0);

  constructor(private readonly fetchPage: (offset: number, limit: number) => Promise<TrackPage>) {}

  async first(): Promise<this> {
    const page = await this.fetchPage(0, TRACK_PAGE);
    this.rows = page.items.map(fromTrack);
    this.total = page.total;
    return this;
  }

  more = async () => {
    const page = await this.fetchPage(this.rows.length, TRACK_PAGE);
    this.rows = [...this.rows, ...page.items.map(fromTrack)];
    this.total = page.total;
    if (page.items.length === 0) this.total = this.rows.length;
  };
}
