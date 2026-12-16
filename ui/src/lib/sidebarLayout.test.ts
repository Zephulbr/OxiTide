import { describe, expect, it } from "vitest";
import { LAYOUT_KEY } from "./collectionLayout.svelte";
import {
  LINE,
  SIDEBAR_LAYOUT_KEY,
  createSidebarLayout,
  fromRows,
  migrateCollectionLayout,
  morePages,
  moveItem,
  normalizePages,
  normalizeSidebarLayout,
  reorderSubset,
  shownPages,
  toRows,
} from "./sidebarLayout.svelte";
import { pageCatalog } from "./sidebarPages";

type LayoutStorage = Pick<Storage, "getItem" | "setItem">;

function fakeStorage(seed: Record<string, string> = {}): LayoutStorage & { saved(): unknown } {
  const map = new Map<string, string>(Object.entries(seed));
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => void map.set(key, value),
    saved: () => JSON.parse(map.get(SIDEBAR_LAYOUT_KEY) ?? "null"),
  };
}

const TIDAL = pageCatalog("tidal")!;
const LOCAL = pageCatalog("local")!;

describe("page layout helpers", () => {
  it("defaults TIDAL to Feed and the old four shown, three under Show more", () => {
    const pages = normalizePages(undefined, TIDAL);
    expect(shownPages(pages)).toEqual(["feed", "playlists", "albums", "tracks", "later"]);
    expect(morePages(pages)).toEqual(["mixes", "profiles", "purchases"]);
    expect(pages.more).toBe(false);
  });

  it("shows every Local page by default", () => {
    expect(shownPages(normalizePages(undefined, LOCAL))).toEqual([
      "local-albums",
      "local-artists",
      "local-tracks",
      "local-folders",
      "local-tag-health",
    ]);
  });

  it("drops unknown and repeated pages and appends missing ones below the line", () => {
    const pages = normalizePages({ order: ["local-tracks", "bogus", "local-tracks", "local-albums"], split: 9, more: true }, LOCAL);
    expect(pages.order.slice(0, 2)).toEqual(["local-tracks", "local-albums"]);
    expect(new Set(pages.order)).toEqual(new Set(LOCAL.keys));
    // The split is clamped to the saved pages, so the new ones start under Show more.
    expect(pages.split).toBe(2);
    expect(pages.more).toBe(true);
  });

  it("takes the defaults when nothing usable is saved, keeping Show more", () => {
    expect(normalizePages({ order: [], split: 0, more: true }, LOCAL)).toEqual({
      order: [...LOCAL.keys],
      split: LOCAL.split,
      more: true,
    });
    expect(normalizePages("nope", LOCAL).split).toBe(LOCAL.split);
  });

  it("round-trips rows with the line at the split", () => {
    const rows = toRows({ order: ["albums", "playlists"], split: 1 });
    expect(rows).toEqual(["albums", LINE, "playlists"]);
    expect(fromRows(rows)).toEqual({ order: ["albums", "playlists"], split: 1 });
  });

  it("moves an item, the line included", () => {
    expect(moveItem(["a", "b", LINE, "c"], 0, 3)).toEqual(["b", LINE, "c", "a"]);
    expect(moveItem(["a", "b", LINE, "c"], 2, 0)).toEqual([LINE, "a", "b", "c"]);
  });
});

describe("the sources' order", () => {
  it("moves a source within the sidebar's subset and leaves the others in place", () => {
    // Jellyfin is off, so the sidebar lists TIDAL and Local only.
    expect(reorderSubset(["tidal", "jellyfin", "local"], ["tidal", "local"], 1, 0)).toEqual([
      "local",
      "jellyfin",
      "tidal",
    ]);
    expect(reorderSubset(["a", "b", "c"], ["a", "b", "c"], 0, 2)).toEqual(["b", "c", "a"]);
  });
});

describe("saved sidebar layouts", () => {
  it("reads each field and drops anything malformed", () => {
    const prefs = normalizeSidebarLayout({
      view: "switcher",
      hidden: ["local", "local", 3, "Bad Key"],
      open: "local",
      pages: { tidal: { order: ["albums"], split: 1 }, "no good": { order: [] }, local: "x" },
    });
    expect(prefs.view).toBe("switcher");
    expect(prefs.hidden).toEqual(["local"]);
    expect(prefs.open).toBe("local");
    expect(prefs.expanded).toBeNull();
    expect(Object.keys(prefs.pages)).toEqual(["tidal"]);
    expect(normalizeSidebarLayout({ view: "grid" }).view).toBe("stacked");
    expect(normalizeSidebarLayout({ expanded: ["local", "local", 3, "tidal"] }).expanded).toEqual(["local", "tidal"]);
    expect(normalizeSidebarLayout({ expanded: "local" }).expanded).toBeNull();
    expect(normalizeSidebarLayout(null)).toEqual({ view: "stacked", hidden: [], open: null, expanded: null, pages: {} });
  });

  it("turns the old My Collection layout into TIDAL's pages, Feed first and shown", () => {
    const prefs = migrateCollectionLayout({
      order: ["tracks", "albums", "playlists", "later", "mixes", "profiles", "purchases"],
      split: 2,
      open: true,
    });
    expect(prefs.pages.tidal).toEqual({
      order: ["feed", "tracks", "albums", "playlists", "later", "mixes", "profiles", "purchases"],
      split: 3,
      more: true,
    });
  });
});

describe("the sidebar layout store", () => {
  it("migrates the old collection layout on first load", () => {
    const old = JSON.stringify({ order: ["purchases", "playlists", "albums", "tracks", "later", "mixes", "profiles"], split: 1, open: false });
    const layout = createSidebarLayout(fakeStorage({ [LAYOUT_KEY]: old }));
    expect(shownPages(layout.pages("tidal", "tidal"))).toEqual(["feed", "purchases"]);
  });

  it("prefers its own save over the old layout", () => {
    const own = JSON.stringify({ view: "switcher", pages: {} });
    const old = JSON.stringify({ order: ["purchases"], split: 1 });
    const layout = createSidebarLayout(fakeStorage({ [SIDEBAR_LAYOUT_KEY]: own, [LAYOUT_KEY]: old }));
    expect(layout.prefs.view).toBe("switcher");
    expect(layout.pages("tidal", "tidal").order[0]).toBe("feed");
  });

  it("survives corrupt data", () => {
    const layout = createSidebarLayout(fakeStorage({ [SIDEBAR_LAYOUT_KEY]: "{nope" }));
    expect(layout.prefs.view).toBe("stacked");
    expect(layout.pages("local", "local").split).toBe(5);
  });

  it("moves a page below the line and saves it", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    // Rows: albums artists tracks folders tag-health | line
    layout.movePage("local", "local", 0, 5);
    expect(shownPages(layout.pages("local", "local"))).toEqual([
      "local-artists",
      "local-tracks",
      "local-folders",
      "local-tag-health",
    ]);
    expect(morePages(layout.pages("local", "local"))).toEqual(["local-albums"]);
    expect(storage.saved()).toMatchObject({ pages: { local: { split: 4 } } });
  });

  it("hides and shows a source, sets the view and the open source", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    layout.setHidden("local", true);
    layout.setView("switcher");
    layout.setOpen("tidal");
    expect(storage.saved()).toMatchObject({ view: "switcher", hidden: ["local"], open: "tidal" });
    layout.setHidden("local", false);
    expect(layout.prefs.hidden).toEqual([]);
  });

  it("resets the pages and shows every source, keeping the view, the open source and Show more", () => {
    const layout = createSidebarLayout(fakeStorage());
    layout.movePage("tidal", "tidal", 0, 8);
    layout.setMore("tidal", "tidal", true);
    layout.setHidden("local", true);
    layout.setView("switcher");
    layout.setOpen("local");
    layout.reset();
    expect(layout.pages("tidal", "tidal")).toEqual({ order: [...TIDAL.keys], split: TIDAL.split, more: true });
    expect(layout.prefs.hidden).toEqual([]);
    expect(layout.prefs.view).toBe("switcher");
    expect(layout.prefs.open).toBe("local");
  });

  it("has no pages for a kind without a catalog", () => {
    const layout = createSidebarLayout(fakeStorage());
    expect(layout.pages("jellyfin", "jellyfin")).toEqual({ order: [], split: 0, more: false });
  });
});
