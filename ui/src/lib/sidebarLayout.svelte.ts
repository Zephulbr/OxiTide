import { LAYOUT_KEY as COLLECTION_LAYOUT_KEY, normalizeLayout } from "./collectionLayout.svelte";
import { pageCatalog, type PageCatalog } from "./sidebarPages";

/// The sidebar's arrangement (spec 2026-12-09 sidebar sources): how the sources block is shown,
/// which sources it hides, which one is open, each source's pages with their line, and OxiTide's
/// own playlists' line and pins. The sources' order is not here: it is `[sources]` order (Settings → Sources, `set_source_order`).
export const SIDEBAR_LAYOUT_KEY = "oxitide.sidebar-layout";

/// SB-D1: the one model shown two ways.
export type SourcesView = "stacked" | "switcher";

/// What the Switcher's keys show (2026-12-18): each source's logo, its name, or both (the name
/// resting on the logo).
export type SwitcherKeys = "logo" | "name" | "both";

/// One source's pages: every page once, how many sit above the line (always shown), and
/// whether the ones below it (under "Show more") are expanded.
export interface PageLayout {
  order: string[];
  split: number;
  more: boolean;
}

/// OxiTide's own playlists (SB-D11): how many show above the line, whether the rest (under
/// "Show more") are expanded, and the pinned ones, in pin order. Pins are playlist ids as
/// saved; `arrangeOwn` reads them against the list, so a deleted playlist's pin never shows.
export interface OwnLayout {
  split: number;
  more: boolean;
  pinned: string[];
}

/// How many OxiTide playlists show by default.
export const OWN_SPLIT = 5;

/// A source's playlist tree (SB-D11, TIDAL's): how many top-level entries show above the line (a
/// folder counts as one), and whether the rest (under "Show more") are expanded.
export interface TreeLayout {
  split: number;
  more: boolean;
}

/// How many top-level entries of a playlist tree show by default: as many as OxiTide playlists.
/// Its rows are taller (44px covers), so five already fill about the height of nine own rows.
export const TREE_SPLIT = 5;

export interface SidebarLayoutPrefs {
  view: SourcesView;
  /// What the Switcher's keys show; kept while Stacked is picked.
  keys: SwitcherKeys;
  /// Source keys hidden from the sidebar. Hiding does not turn a source off.
  hidden: string[];
  /// The selected source's key, the one on the Switcher's and the rail's plate (SB-D4); null
  /// until one has been opened.
  open: string | null;
  /// Stacked: the sources shown expanded, each opened and closed on its own. Null until the
  /// first one is toggled; until then the selected source is the expanded one.
  expanded: string[] | null;
  /// Each source's pages by source key, as saved; `pages()` reads them against the catalog.
  pages: Record<string, PageLayout>;
  own: OwnLayout;
  /// Where OxiTide's playlists sit among the sources (2026-12-17): how many of Arrange's
  /// sources (hidden ones included) come before them. 0, first, by default. The sources'
  /// order itself stays in config; this is kept beside it.
  ownAt: number;
  /// The playlists' eye: hidden from the sidebar at rest (they stay in the add-to-playlist
  /// menu and in search).
  ownHidden: boolean;
  /// Each source's playlist tree by source key (TIDAL's), as saved; `tree()` reads them.
  trees: Record<string, TreeLayout>;
  /// Tag health's issue count shows in the sidebar (a to-do: the warning dot and the number).
  /// Settings' card keeps its count either way.
  issueCount: boolean;
}

/// An arrange-mode row: a page, or the line itself.
export const LINE = "line";

export function defaultPages(catalog: Pick<PageCatalog, "keys" | "split">): PageLayout {
  return { order: [...catalog.keys], split: catalog.split, more: false };
}

/// A saved page layout made safe against the catalog: unknown and repeated keys dropped, and a
/// page the save lacks (one added since) put after the page it joins, or else below the line, so
/// no page is ever lost.
export function normalizePages(raw: unknown, catalog: Pick<PageCatalog, "keys" | "split" | "joins">): PageLayout {
  const fallback = defaultPages(catalog);
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return fallback;
  const record = raw as Record<string, unknown>;
  if (!Array.isArray(record.order)) return fallback;
  const order: string[] = [];
  for (const key of record.order) {
    if (typeof key === "string" && catalog.keys.includes(key) && !order.includes(key)) order.push(key);
  }
  const kept = order.length;
  // Nothing usable saved (or a reset that kept only Show more): the catalog's own order.
  if (kept === 0) return { ...fallback, more: record.more === true };
  let split =
    typeof record.split === "number" && Number.isInteger(record.split)
      ? Math.max(0, Math.min(kept, record.split))
      : Math.min(kept, catalog.split);
  for (const key of catalog.keys) {
    if (order.includes(key)) continue;
    const place = order.indexOf(catalog.joins?.[key] ?? "") + 1;
    if (place === 0) {
      order.push(key);
      continue;
    }
    order.splice(place, 0, key);
    if (place <= split) split += 1;
  }
  return { order, split, more: record.more === true };
}

export function shownPages(layout: PageLayout): string[] {
  return layout.order.slice(0, layout.split);
}

export function morePages(layout: PageLayout): string[] {
  return layout.order.slice(layout.split);
}

/// The arrange list: pages with the line at the split.
export function toRows(layout: Pick<PageLayout, "order" | "split">): string[] {
  return [...layout.order.slice(0, layout.split), LINE, ...layout.order.slice(layout.split)];
}

export function fromRows(rows: readonly string[]): { order: string[]; split: number } {
  const split = rows.indexOf(LINE);
  return { order: rows.filter((row) => row !== LINE), split: split < 0 ? rows.length : split };
}

/// The items with the one at `from` moved to index `to`.
export function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  const next = [...items];
  if (from < 0 || from >= next.length) return next;
  const [item] = next.splice(from, 1);
  next.splice(Math.max(0, Math.min(next.length, to)), 0, item);
  return next;
}

/// The full source order after moving one source within the sidebar's subset of it (the
/// enabled sources it can show): the subset's slots in the full order keep their places and
/// take the subset's new order, so a source the sidebar does not list never moves.
export function reorderSubset(full: readonly string[], subset: readonly string[], from: number, to: number): string[] {
  const moved = moveItem(subset, from, to);
  const inSubset = new Set(subset);
  let next = 0;
  return full.map((key) => (inSubset.has(key) ? moved[next++] : key));
}

/// OxiTide's playlists as a section among the sources, in Arrange's list. Not a source key
/// (`@` is outside their shape), so it never collides with one.
export const OWN_SECTION = "@own";

/// Arrange's sections: the sources' keys with OxiTide's playlists at `ownAt` (clamped).
export function sectionRows(keys: readonly string[], ownAt: number): string[] {
  const at = Math.max(0, Math.min(keys.length, ownAt));
  return [...keys.slice(0, at), OWN_SECTION, ...keys.slice(at)];
}

/// A section moved from one index of `sectionRows` to another: the sources' new order and
/// the playlists' new place. Moving a source past the playlists moves the playlists' place.
export function moveSection(
  keys: readonly string[],
  ownAt: number,
  from: number,
  to: number,
): { keys: string[]; ownAt: number } {
  const rows = moveItem(sectionRows(keys, ownAt), from, to);
  return { keys: rows.filter((row) => row !== OWN_SECTION), ownAt: rows.indexOf(OWN_SECTION) };
}

/// Where the playlists show among the sources the sidebar shows (hidden ones left out): as
/// many as come before them in Arrange's list. The stored place never changes for it.
export function ownShownAt(keys: readonly string[], hidden: readonly string[], ownAt: number): number {
  return keys.slice(0, Math.max(0, ownAt)).filter((key) => !hidden.includes(key)).length;
}

/// The full source order with `subset`'s slots taking `next`'s order (the same keys): a
/// source the sidebar does not list keeps its place.
export function applySubsetOrder(full: readonly string[], subset: readonly string[], next: readonly string[]): string[] {
  const inSubset = new Set(subset);
  let at = 0;
  return full.map((key) => (inSubset.has(key) ? next[at++] : key));
}

/// OxiTide's playlists in sidebar order (SB-D11).
export interface OwnArrangement<T> {
  /// The pinned playlists first, in pin order, then the rest in the list's own order (the
  /// backend's: most recently changed first).
  order: T[];
  /// The pins that name a playlist in the list, in pin order.
  pinned: string[];
  /// Where the line sits: how many of `order` show above it. Pins always show, so it is never
  /// fewer than the pins, and never more than the list.
  split: number;
}

export function arrangeOwn<T extends { id: string }>(list: readonly T[], own: OwnLayout): OwnArrangement<T> {
  const byId = new Map(list.map((item) => [item.id, item]));
  const pinned = own.pinned.filter((id) => byId.has(id));
  const pins = new Set(pinned);
  const order = [...pinned.map((id) => byId.get(id) as T), ...list.filter((item) => !pins.has(item.id))];
  return { order, pinned, split: Math.min(order.length, Math.max(own.split, pinned.length)) };
}

/// The rows the sidebar lists at rest: those above the line, or all of them with Show more
/// expanded. A playlist in `keep` (the one played from, the one open) stays listed in its place
/// while it would be hidden, so it always has a row (SB-D6). `hidden` is what Show more holds.
export function ownRestRows<T extends { id: string }>(
  arranged: OwnArrangement<T>,
  more: boolean,
  keep: readonly (string | null)[],
): LineRows<T> {
  return lineRows(arranged.order, arranged.split, more, (item) => keep.includes(item.id));
}

/// A list cut by a line: what shows, how many Show more holds, and whether there is a Show more.
export interface LineRows<T> {
  rows: T[];
  hidden: number;
  hasMore: boolean;
}

/// The rows a line lets show at rest: the first `split`, or all with Show more expanded. A row
/// `kept` stays listed in its place while it would be hidden (SB-D6, SB-D11).
export function lineRows<T>(order: readonly T[], split: number, more: boolean, kept: (item: T) => boolean): LineRows<T> {
  const hasMore = order.length > split;
  if (!hasMore || more) return { rows: [...order], hidden: 0, hasMore };
  const rows = order.filter((item, i) => i < split || kept(item));
  return { rows, hidden: order.length - rows.length, hasMore };
}

const VIEWS: readonly SourcesView[] = ["stacked", "switcher"];
const KEYS: readonly SwitcherKeys[] = ["logo", "name", "both"];
/// Source keys are short identifiers (`valid_search_scope`'s shape in Rust).
const KEY_SHAPE = /^[a-z0-9_-]{1,32}$/;

function isKey(value: unknown): value is string {
  return typeof value === "string" && KEY_SHAPE.test(value);
}

export function defaultOwn(): OwnLayout {
  return { split: OWN_SPLIT, more: false, pinned: [] };
}

/// A saved own-playlists layout made safe: an integer split of 0 or more (else the default),
/// and the pins as distinct strings. Pins are not checked against the list here: before the
/// list loads, every pin would look stale.
export function normalizeOwn(raw: unknown): OwnLayout {
  const own = defaultOwn();
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return own;
  const record = raw as Record<string, unknown>;
  if (typeof record.split === "number" && Number.isInteger(record.split) && record.split >= 0) own.split = record.split;
  own.more = record.more === true;
  if (Array.isArray(record.pinned)) {
    own.pinned = [...new Set(record.pinned.filter((id): id is string => typeof id === "string" && id.length > 0))];
  }
  return own;
}

/// A saved tree line made safe: an integer split of 0 or more (else the default).
export function normalizeTree(raw: unknown): TreeLayout {
  const tree: TreeLayout = { split: TREE_SPLIT, more: false };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return tree;
  const record = raw as Record<string, unknown>;
  if (typeof record.split === "number" && Number.isInteger(record.split) && record.split >= 0) tree.split = record.split;
  tree.more = record.more === true;
  return tree;
}

export function defaultSidebarLayout(): SidebarLayoutPrefs {
  return {
    view: "stacked",
    keys: "both",
    hidden: [],
    open: null,
    expanded: null,
    pages: {},
    own: defaultOwn(),
    ownAt: 0,
    ownHidden: false,
    trees: {},
    issueCount: true,
  };
}

/// Saved data made safe, field by field; anything malformed takes its default.
export function normalizeSidebarLayout(raw: unknown): SidebarLayoutPrefs {
  const prefs = defaultSidebarLayout();
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return prefs;
  const record = raw as Record<string, unknown>;
  if (VIEWS.includes(record.view as SourcesView)) prefs.view = record.view as SourcesView;
  if (KEYS.includes(record.keys as SwitcherKeys)) prefs.keys = record.keys as SwitcherKeys;
  if (Array.isArray(record.hidden)) {
    prefs.hidden = [...new Set(record.hidden.filter(isKey))];
  }
  if (isKey(record.open)) prefs.open = record.open;
  if (Array.isArray(record.expanded)) prefs.expanded = [...new Set(record.expanded.filter(isKey))];
  const pages = record.pages;
  if (typeof pages === "object" && pages !== null && !Array.isArray(pages)) {
    for (const [key, value] of Object.entries(pages as Record<string, unknown>)) {
      if (!isKey(key) || typeof value !== "object" || value === null || Array.isArray(value)) continue;
      const entry = value as Record<string, unknown>;
      if (!Array.isArray(entry.order)) continue;
      prefs.pages[key] = {
        order: entry.order.filter((item): item is string => typeof item === "string"),
        split: typeof entry.split === "number" ? entry.split : NaN,
        more: entry.more === true,
      };
    }
  }
  prefs.own = normalizeOwn(record.own);
  if (typeof record.ownAt === "number" && Number.isInteger(record.ownAt) && record.ownAt >= 0) prefs.ownAt = record.ownAt;
  prefs.ownHidden = record.ownHidden === true;
  const trees = record.trees;
  if (typeof trees === "object" && trees !== null && !Array.isArray(trees)) {
    for (const [key, value] of Object.entries(trees as Record<string, unknown>)) {
      if (isKey(key)) prefs.trees[key] = normalizeTree(value);
    }
  }
  prefs.issueCount = record.issueCount !== false;
  return prefs;
}

/// The old My Collection layout as TIDAL's pages: Feed (a top item until now, always shown)
/// first and above the line, then the collection's own order, line and Show more state.
export function migrateCollectionLayout(raw: unknown): SidebarLayoutPrefs {
  const old = normalizeLayout(raw);
  return {
    ...defaultSidebarLayout(),
    pages: { tidal: { order: ["feed", ...old.order], split: old.split + 1, more: old.open } },
  };
}

export interface SidebarLayout {
  readonly prefs: SidebarLayoutPrefs;
  /// A source's pages, read against its kind's catalog (none for a kind without pages).
  pages(key: string, kind: string): PageLayout;
  /// Moves an arrange row (a page or the line) of a source from one index to another.
  movePage(key: string, kind: string, from: number, to: number): void;
  setMore(key: string, kind: string, more: boolean): void;
  setView(view: SourcesView): void;
  setKeys(keys: SwitcherKeys): void;
  setHidden(key: string, hidden: boolean): void;
  /// Selects a source (the plate's). Given `shown`, what Stacked shows expanded now, it also
  /// expands the source there, keeping the others.
  setOpen(key: string, shown?: readonly string[]): void;
  /// Stacked: expands or collapses one source, leaving the others as they are (SB-D4).
  toggle(key: string, shown: readonly string[]): void;
  /// OxiTide playlists: puts the line where `split` playlists show above it.
  setOwnSplit(split: number): void;
  setOwnMore(more: boolean): void;
  /// Pins a playlist (last among the pins) or unpins it.
  setPinned(id: string, pinned: boolean): void;
  /// Moves a pin within `shown`, the pins as the sidebar lists them (`arrangeOwn`'s). A saved
  /// pin the list lacks keeps its place, so this never drops a pin of a list not yet loaded.
  movePin(shown: readonly string[], from: number, to: number): void;
  /// Shows or hides Tag health's issue count in the sidebar (Reset keeps it).
  setIssueCount(show: boolean): void;
  /// Puts OxiTide's playlists after `at` of Arrange's sources.
  setOwnAt(at: number): void;
  /// The playlists' eye: hides them from the sidebar at rest, or shows them.
  setOwnHidden(hidden: boolean): void;
  /// A source's playlist tree line (the defaults until set).
  tree(key: string): TreeLayout;
  setTreeSplit(key: string, split: number): void;
  setTreeMore(key: string, more: boolean): void;
  /// Every source's pages and line, the playlists' line and each tree's line back to the
  /// defaults, and every source and the playlists shown. The view and what its keys show, the
  /// open source, each Show more state, the pins, the sources' order and the playlists' place
  /// are kept.
  reset(): void;
}

type LayoutStorage = Pick<Storage, "getItem" | "setItem">;

function read(storage: LayoutStorage, key: string): unknown {
  const raw = storage.getItem(key);
  return raw === null ? undefined : JSON.parse(raw);
}

function load(storage: LayoutStorage): SidebarLayoutPrefs {
  try {
    const saved = read(storage, SIDEBAR_LAYOUT_KEY);
    if (saved !== undefined) return normalizeSidebarLayout(saved);
  } catch {
    // Corrupt JSON, or storage that throws: the defaults below.
    return defaultSidebarLayout();
  }
  try {
    const old = read(storage, COLLECTION_LAYOUT_KEY);
    return old === undefined ? defaultSidebarLayout() : migrateCollectionLayout(old);
  } catch {
    return defaultSidebarLayout();
  }
}

const NO_PAGES: Pick<PageCatalog, "keys" | "split"> = { keys: [], split: 0 };

/// The persisted sidebar arrangement, shared by the sidebar and the Hi-Fi Rack's library tray
/// (TIDAL's page order). The factory takes its storage so tests can pass a fake;
/// `sidebarLayout()` binds the app-wide singleton to localStorage.
export function createSidebarLayout(storage: LayoutStorage): SidebarLayout {
  let prefs = $state<SidebarLayoutPrefs>(load(storage));

  function persist() {
    try {
      storage.setItem(SIDEBAR_LAYOUT_KEY, JSON.stringify(prefs));
    } catch {
      // Full or blocked storage: the change still holds for this session.
    }
  }

  function pagesOf(key: string, kind: string): PageLayout {
    return normalizePages(prefs.pages[key], pageCatalog(kind) ?? NO_PAGES);
  }

  function setPages(key: string, next: PageLayout) {
    prefs = { ...prefs, pages: { ...prefs.pages, [key]: next } };
    persist();
  }

  function setOwn(next: OwnLayout) {
    prefs = { ...prefs, own: next };
    persist();
  }

  function treeOf(key: string): TreeLayout {
    return prefs.trees[key] ?? { split: TREE_SPLIT, more: false };
  }

  function setTree(key: string, next: TreeLayout) {
    prefs = { ...prefs, trees: { ...prefs.trees, [key]: next } };
    persist();
  }

  return {
    get prefs() {
      return prefs;
    },
    pages: pagesOf,
    movePage(key, kind, from, to) {
      if (from === to) return;
      const current = pagesOf(key, kind);
      setPages(key, { ...current, ...fromRows(moveItem(toRows(current), from, to)) });
    },
    setMore(key, kind, more) {
      const current = pagesOf(key, kind);
      if (current.more === more) return;
      setPages(key, { ...current, more });
    },
    setView(view) {
      if (prefs.view === view) return;
      prefs = { ...prefs, view };
      persist();
    },
    setKeys(keys) {
      if (prefs.keys === keys) return;
      prefs = { ...prefs, keys };
      persist();
    },
    setHidden(key, hidden) {
      if (prefs.hidden.includes(key) === hidden) return;
      prefs = { ...prefs, hidden: hidden ? [...prefs.hidden, key] : prefs.hidden.filter((k) => k !== key) };
      persist();
    },
    setOpen(key, shown) {
      // Selecting from the Switcher or the rail (no `shown`) leaves Stacked's set alone.
      const expanded = shown === undefined ? prefs.expanded : shown.includes(key) ? [...shown] : [...shown, key];
      const same =
        expanded === prefs.expanded ||
        (expanded !== null &&
          prefs.expanded !== null &&
          expanded.length === prefs.expanded.length &&
          expanded.every((k) => prefs.expanded?.includes(k)));
      if (prefs.open === key && same) return;
      prefs = { ...prefs, open: key, expanded };
      persist();
    },
    toggle(key, shown) {
      if (shown.includes(key)) {
        prefs = { ...prefs, expanded: shown.filter((k) => k !== key) };
      } else {
        prefs = { ...prefs, open: key, expanded: [...shown, key] };
      }
      persist();
    },
    setOwnSplit(split) {
      const next = Math.max(0, Math.floor(split));
      if (!Number.isFinite(next) || prefs.own.split === next) return;
      setOwn({ ...prefs.own, split: next });
    },
    setOwnMore(more) {
      if (prefs.own.more === more) return;
      setOwn({ ...prefs.own, more });
    },
    setPinned(id, pinned) {
      if (prefs.own.pinned.includes(id) === pinned) return;
      setOwn({ ...prefs.own, pinned: pinned ? [...prefs.own.pinned, id] : prefs.own.pinned.filter((p) => p !== id) });
    },
    movePin(shown, from, to) {
      if (from === to) return;
      setOwn({ ...prefs.own, pinned: reorderSubset(prefs.own.pinned, shown, from, to) });
    },
    setIssueCount(show) {
      if (prefs.issueCount === show) return;
      prefs = { ...prefs, issueCount: show };
      persist();
    },
    setOwnAt(at) {
      const next = Math.max(0, Math.floor(at));
      if (!Number.isFinite(next) || prefs.ownAt === next) return;
      prefs = { ...prefs, ownAt: next };
      persist();
    },
    setOwnHidden(hidden) {
      if (prefs.ownHidden === hidden) return;
      prefs = { ...prefs, ownHidden: hidden };
      persist();
    },
    tree: treeOf,
    setTreeSplit(key, split) {
      const next = Math.max(0, Math.floor(split));
      const current = treeOf(key);
      if (!Number.isFinite(next) || current.split === next) return;
      setTree(key, { ...current, split: next });
    },
    setTreeMore(key, more) {
      const current = treeOf(key);
      if (current.more === more) return;
      setTree(key, { ...current, more });
    },
    reset() {
      const pages: Record<string, PageLayout> = {};
      for (const [key, saved] of Object.entries(prefs.pages)) {
        // Only the Show more state survives; the order and line come from the catalog.
        if (saved.more) pages[key] = { order: [], split: 0, more: true };
      }
      const trees: Record<string, TreeLayout> = {};
      for (const [key, saved] of Object.entries(prefs.trees)) trees[key] = { split: TREE_SPLIT, more: saved.more };
      // Pins are mostly set outside Arrange; one button does not clear them all.
      // Every section shows again, the playlists too; their place is part of the order, kept.
      prefs = { ...prefs, hidden: [], ownHidden: false, pages, own: { ...prefs.own, split: OWN_SPLIT }, trees };
      persist();
    },
  };
}

let singleton: SidebarLayout | null = null;

export function sidebarLayout(): SidebarLayout {
  singleton ??= createSidebarLayout(storageOrMemory());
  return singleton;
}

/// Where localStorage is unavailable (some test environments): the layout still works for
/// the session, it just is not kept.
function storageOrMemory(): LayoutStorage {
  try {
    if (globalThis.localStorage) return globalThis.localStorage;
  } catch {
    // An embedder may throw on the property getter itself.
  }
  const items = new Map<string, string>();
  return { getItem: (key) => items.get(key) ?? null, setItem: (key, value) => void items.set(key, value) };
}
