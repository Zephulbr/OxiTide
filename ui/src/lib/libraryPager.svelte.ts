import type { Paged } from "./api";

/// The most one `library_*` call returns: the command clamps a page's limit to
/// 200 (commands.rs), so a page asked for more is shortened and the offset
/// advances by what came back.
export const LIBRARY_PAGE = 200;

export interface PagedList<T> {
  /// The items loaded so far, in the order the library gave them.
  readonly items: readonly T[];
  /// The size of the whole result, as the last page reported it.
  readonly total: number;
  readonly loading: boolean;
  /// The last page's failure, as the command said it (empty when none).
  readonly error: string;
  /// Every item is loaded.
  readonly done: boolean;
  /// Loads the next page. A failure lands in `error`; calling again retries.
  loadMore(): Promise<void>;
  /// Loads the remaining pages. A sort or filter over the whole list needs them.
  ensureAll(): Promise<void>;
  /// Forgets the list: the next `loadMore` starts from the first item, and a
  /// page still in flight for the old list is dropped when it lands.
  reset(): void;
}

/// A list the library pages through. `fetch` gets an offset and a limit; the
/// rows that come back are appended as they are, so an item keeps its identity
/// and the selection and row state built on it survive a later page.
export function createPagedList<T>(
  fetch: (offset: number, limit: number) => Promise<Paged<T>>,
  pageSize: number = LIBRARY_PAGE,
): PagedList<T> {
  let items = $state.raw<T[]>([]);
  let total = $state(0);
  let loaded = $state(false);
  let loading = $state(false);
  let error = $state("");
  let generation = 0;
  let inFlight: Promise<void> | null = null;

  function loadMore(): Promise<void> {
    if (inFlight !== null) return inFlight;
    if (loaded && items.length >= total) return Promise.resolve();
    const current = generation;
    const offset = items.length;
    loading = true;
    error = "";
    const request = fetch(offset, pageSize).then(
      (page) => {
        if (current !== generation) return;
        items = [...items, ...page.items];
        // An empty page ends the list even if the total claims more: a count
        // that disagrees with the rows must not make `ensureAll` spin.
        total = page.items.length === 0 ? items.length : page.total;
        loaded = true;
      },
      (failure: unknown) => {
        if (current === generation) error = String(failure);
      },
    );
    inFlight = request.then(() => {
      if (current === generation) {
        loading = false;
        inFlight = null;
      }
    });
    return inFlight;
  }

  return {
    get items() {
      return items;
    },
    get total() {
      return total;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get done() {
      return loaded && items.length >= total;
    },
    loadMore,
    async ensureAll() {
      while (error === "" && !(loaded && items.length >= total)) {
        const before = items.length;
        await loadMore();
        if (error !== "" || items.length === before) return;
      }
    },
    reset() {
      generation += 1;
      items = [];
      total = 0;
      loaded = false;
      loading = false;
      error = "";
      inFlight = null;
    },
  };
}
