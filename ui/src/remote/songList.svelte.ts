import type { Remote } from "./context";
import type { RowTrack } from "./convert";
import { FILTER_MIN, filterRows, findRows, matchesThenRest } from "./filter";
import { t } from "./i18n.svelte";
import type { Findable } from "./keys.svelte";
import type { TrackPaging } from "./paged.svelte";

/// The PC plays at most this many tracks from one call.
const PLAY_CAP = 5000;

export interface SongListOptions {
  /// The rest of a list that is read page by page.
  paging?: () => TrackPaging | null;
  /// One album, playlist or mix: when what plays is in it, its Play key pauses and goes on. Everything you ever
  /// hearted also holds most of what plays from elsewhere, so there Play always means the list.
  whole?: boolean;
}

/// A page's songs, shared by its keys (`KeyBar.svelte`) and the rows: what the filter leaves, the pages still to read,
/// and playing or adding all of it.
export class SongList implements Findable {
  query = $state("");
  loadingMore = $state(false);
  /// The rest is being read before all of it plays or is added.
  preparing = $state(false);
  /// The rest is being read for the filter.
  filling = $state(false);
  failed = $state(false);

  readonly rows = $derived.by(() => this.rowsOf());
  readonly paging = $derived.by(() => this.options.paging?.() ?? null);
  readonly hasMore = $derived.by(() => !!this.paging && !this.paging.done);
  readonly filtered = $derived(this.query.trim() !== "");
  /// A mistyped name is only taken for another one once every track is there to be it.
  readonly found = $derived.by(() =>
    this.hasMore ? { rows: filterRows(this.rows, this.query), corrected: null } : findRows(this.rows, this.query),
  );
  readonly shown = $derived.by(() => this.found.rows);
  /// Long enough to look for something in it.
  readonly long = $derived.by(() => this.filtered || this.rows.length + (this.paging?.left ?? 0) >= FILTER_MIN);

  private readonly ids = $derived.by(() => new Set(this.rows.map((row) => row.trackId)));
  /// What plays, or is paused, is one of these.
  readonly on = $derived.by(() => {
    const id = this.remote.store.state?.current?.trackId;
    return this.options.whole === true && !!id && this.ids.has(id);
  });
  readonly sounding = $derived.by(() => this.on && this.remote.store.state?.playing === true);

  get label(): string {
    return t("filter.tracks");
  }

  /// One page load at a time: the end of the list, the keys and the filter all page through `paging.more`, which
  /// reads from the pager's next offset, so two overlapping calls would read the same page twice.
  private inflight: Promise<void> | null = null;

  constructor(
    private readonly remote: Pick<Remote, "actions" | "api" | "store">,
    private readonly rowsOf: () => RowTrack[],
    private readonly options: SongListOptions = {},
  ) {}

  private step(): Promise<void> {
    this.inflight ??= this.paging!.more().finally(() => (this.inflight = null));
    return this.inflight;
  }

  /// Loads pages until `cap` tracks are in or the list is read to its end. Every page moves the pager on (a page of
  /// unavailable tracks brings no rows but is not the end), so this always finishes.
  private async fill(cap: number) {
    while (this.paging && !this.paging.done && this.rows.length < cap) await this.step();
  }

  async loadMore() {
    if (this.loadingMore || !this.hasMore) return;
    this.loadingMore = true;
    this.failed = false;
    try {
      await this.step();
    } catch (e) {
      this.failed = true;
      this.remote.actions.fail(e);
    } finally {
      this.loadingMore = false;
    }
  }

  /// A filter covers the whole list, not just the pages scrolled so far.
  async fillForFilter() {
    if (this.filling || !this.hasMore) return;
    this.filling = true;
    this.failed = false;
    try {
      await this.fill(Infinity);
    } catch (e) {
      this.failed = true;
      this.remote.actions.fail(e);
    } finally {
      this.filling = false;
    }
  }

  private async withAll(run: () => Promise<void>) {
    if (this.preparing) return;
    this.preparing = true;
    try {
      await this.fill(PLAY_CAP);
      await run();
    } catch (e) {
      this.remote.actions.fail(e);
    } finally {
      this.preparing = false;
    }
  }

  /// The big Play key: pauses and goes on when this is what plays, else plays the list from its start.
  async press() {
    if (!this.on || this.filtered) return this.playAll(false);
    try {
      await this.remote.api.playPause();
    } catch (e) {
      this.remote.actions.fail(e);
    }
  }

  /// Filtered: Play queues the matches then the rest; Shuffle shuffles the matches.
  playAll(shuffle: boolean) {
    return this.withAll(() => {
      const rows = !this.filtered ? this.rows : shuffle ? this.shown : matchesThenRest(this.shown, this.rows);
      return this.remote.actions.play(rows, 0, shuffle);
    });
  }

  /// A tapped row plays with the rest of the list after it, not only the pages scrolled so far: with shuffle on,
  /// those would shuffle just the newest favorites (issue #7).
  playRow(row: RowTrack) {
    return this.withAll(() => {
      // The rest can add matches above the tapped row, so it is looked for only now.
      const rows = this.filtered ? matchesThenRest(this.shown, this.rows) : this.rows;
      return this.remote.actions.play(rows, Math.max(0, rows.indexOf(row)));
    });
  }

  /// "All" means the whole list (or every match), not the pages scrolled so far.
  withShown(add: (rows: RowTrack[]) => Promise<void>) {
    return this.withAll(() => add(this.shown));
  }
}
