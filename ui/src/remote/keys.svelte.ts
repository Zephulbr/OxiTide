import type { SheetItem } from "./actions.svelte";
import type { Tab } from "./routes";
import type { SongList } from "./songList.svelte";
import type { Source } from "./sources.svelte";

/// Something on the page that can be searched.
export interface Findable {
  query: string;
  /// Whether there is enough of it to look for something in.
  readonly long: boolean;
  /// What the box says while it is empty.
  readonly label: string;
}

/// What a page has to press (owner, after phase 3): all of it lies at the bottom, where a thumb is
/// (`components/KeyBar.svelte`). A page gives it with getters, so it is always what the page has now.
export interface PageKeys {
  /// Whose keys they are.
  readonly title: string;
  /// Where the page's music comes from, when that can be changed.
  readonly source?: { now: Source; use: (source: Source) => void } | null;
  /// The page's menu; without a row there is no key for it.
  readonly menu?: SheetItem[];
  /// What Play and Shuffle play.
  readonly list?: SongList | null;
  /// What stands where Shuffle is otherwise.
  readonly second?: { label: string; icon: "radio"; run: () => void } | null;
  readonly sort?: { label: string; run: () => void } | null;
  /// Leaves only the hearted ones of the list, or shows all again.
  readonly hearted?: { label: string; on: boolean; toggle: () => void } | null;
  readonly find?: Findable | null;
}

/// The keys of every page that is loaded. The bar shows those of the one on top.
export class Keys {
  private over = $state.raw<readonly PageKeys[]>([]);
  private tabs = $state.raw<Partial<Record<Tab, PageKeys>>>({});

  /// The page on top, when one lies over the tabs.
  readonly top = $derived.by(() => this.over[this.over.length - 1] ?? null);

  /// For a page over the tabs, from when it opens. All of them say theirs, so the last one is the top one. Returns the
  /// end of it.
  page(keys: PageKeys): () => void {
    this.over = [...this.over, keys];
    return () => void (this.over = this.over.filter((it) => it !== keys));
  }

  /// For a tab's own page.
  tab(tab: Tab, keys: PageKeys): () => void {
    this.tabs = { ...this.tabs, [tab]: keys };
    return () => {
      if (this.tabs[tab] === keys) this.tabs = { ...this.tabs, [tab]: undefined };
    };
  }

  shown(tab: Tab): PageKeys | null {
    return this.top ?? this.tabs[tab] ?? null;
  }
}

/// How many of them are round, and whether there is any at all.
export function roundKeys(keys: PageKeys): number {
  const one = (there: unknown) => (there ? 1 : 0);
  return one(keys.menu?.length) + 2 * one(keys.list) + one(keys.sort) + one(keys.hearted) + one(keys.find?.long);
}