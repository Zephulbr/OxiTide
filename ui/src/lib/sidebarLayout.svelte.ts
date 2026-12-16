import { LAYOUT_KEY as COLLECTION_LAYOUT_KEY, normalizeLayout } from "./collectionLayout.svelte";
import { pageCatalog, type PageCatalog } from "./sidebarPages";

/// The sidebar's arrangement (spec 2026-12-09 sidebar sources): how the sources block is shown,
/// which sources it hides, which one is open, and each source's pages with their line. The
/// sources' order is not here: it is `[sources]` order (Settings → Sources, `set_source_order`).
export const SIDEBAR_LAYOUT_KEY = "oxitide.sidebar-layout";

/// SB-D1: the one model shown two ways.
export type SourcesView = "stacked" | "switcher";

/// One source's pages: every page once, how many sit above the line (always shown), and
/// whether the ones below it (under "Show more") are expanded.
export interface PageLayout {
  order: string[];
  split: number;
  more: boolean;
}

export interface SidebarLayoutPrefs {
  view: SourcesView;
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
}

/// An arrange-mode row: a page, or the line itself.
export const LINE = "line";

export function defaultPages(catalog: Pick<PageCatalog, "keys" | "split">): PageLayout {
  return { order: [...catalog.keys], split: catalog.split, more: false };
}

/// A saved page layout made safe against the catalog: unknown and repeated keys dropped, and a
/// page the save lacks (one added since) appended below the line, so no page is ever lost.
export function normalizePages(raw: unknown, catalog: Pick<PageCatalog, "keys" | "split">): PageLayout {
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
  for (const key of catalog.keys) if (!order.includes(key)) order.push(key);
  const split =
    typeof record.split === "number" && Number.isInteger(record.split)
      ? Math.max(0, Math.min(kept, record.split))
      : Math.min(kept, catalog.split);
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

const VIEWS: readonly SourcesView[] = ["stacked", "switcher"];
/// Source keys are short identifiers (`valid_search_scope`'s shape in Rust).
const KEY_SHAPE = /^[a-z0-9_-]{1,32}$/;

function isKey(value: unknown): value is string {
  return typeof value === "string" && KEY_SHAPE.test(value);
}

export function defaultSidebarLayout(): SidebarLayoutPrefs {
  return { view: "stacked", hidden: [], open: null, expanded: null, pages: {} };
}

/// Saved data made safe, field by field; anything malformed takes its default.
export function normalizeSidebarLayout(raw: unknown): SidebarLayoutPrefs {
  const prefs = defaultSidebarLayout();
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return prefs;
  const record = raw as Record<string, unknown>;
  if (VIEWS.includes(record.view as SourcesView)) prefs.view = record.view as SourcesView;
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
  setHidden(key: string, hidden: boolean): void;
  /// Selects a source (the plate's). Given `shown`, what Stacked shows expanded now, it also
  /// expands the source there, keeping the others.
  setOpen(key: string, shown?: readonly string[]): void;
  /// Stacked: expands or collapses one source, leaving the others as they are (SB-D4).
  toggle(key: string, shown: readonly string[]): void;
  /// Every source's pages and line back to the defaults, and every source shown. The view,
  /// the open source, each Show more state and the sources' order are kept.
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
    reset() {
      const pages: Record<string, PageLayout> = {};
      for (const [key, saved] of Object.entries(prefs.pages)) {
        // Only the Show more state survives; the order and line come from the catalog.
        if (saved.more) pages[key] = { order: [], split: 0, more: true };
      }
      prefs = { ...prefs, hidden: [], pages };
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
