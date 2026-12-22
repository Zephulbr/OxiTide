import { describe, expect, it } from "vitest";
import { LAYOUT_KEY } from "./collectionLayout.svelte";
import {
  LINE,
  OWN_SECTION,
  OWN_SPLIT,
  SIDEBAR_LAYOUT_KEY,
  TREE_SPLIT,
  applySubsetOrder,
  arrangeOwn,
  createSidebarLayout,
  fromRows,
  lineRows,
  migrateCollectionLayout,
  morePages,
  moveItem,
  moveSection,
  normalizeOwn,
  normalizeTree,
  normalizePages,
  normalizeSidebarLayout,
  ownRestRows,
  ownShownAt,
  reorderSubset,
  sectionRows,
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
      "local-mixes",
      "local-folders",
      "local-tag-health",
    ]);
  });

  it("puts Mixes after Tracks in a layout saved before it, on Tracks' side of the line", () => {
    const saved = { order: ["local-tag-health", "local-tracks", "local-albums", "local-artists", "local-folders"], split: 3, more: false };
    const pages = normalizePages(saved, LOCAL);
    expect(shownPages(pages)).toEqual(["local-tag-health", "local-tracks", "local-mixes", "local-albums"]);
    const under = normalizePages({ ...saved, split: 1 }, LOCAL);
    expect(shownPages(under)).toEqual(["local-tag-health"]);
    expect(morePages(under)).toEqual(["local-tracks", "local-mixes", "local-albums", "local-artists", "local-folders"]);
    // Saved once, it stays where the user puts it.
    const moved = { order: ["local-mixes", "local-albums", "local-artists", "local-tracks", "local-folders", "local-tag-health"], split: 0, more: false };
    expect(normalizePages(moved, LOCAL)).toEqual(moved);
  });

  it("drops unknown and repeated pages and appends missing ones below the line", () => {
    const pages = normalizePages({ order: ["local-tracks", "bogus", "local-tracks", "local-albums"], split: 9, more: true }, LOCAL);
    // Mixes joins Tracks; the others the save lacks start under Show more.
    expect(shownPages(pages)).toEqual(["local-tracks", "local-mixes", "local-albums"]);
    expect(new Set(pages.order)).toEqual(new Set(LOCAL.keys));
    expect(pages.order).toHaveLength(LOCAL.keys.length);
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

describe("OxiTide playlists' order and line", () => {
  /// The backend's order: most recently changed first.
  const list = ["a", "b", "c", "d", "e", "f", "g"].map((id) => ({ id }));
  const ids = (items: readonly { id: string }[]) => items.map((item) => item.id);
  const own = (split: number, pinned: string[] = [], more = false) => ({ split, more, pinned });

  it("puts pins first, in pin order, then the rest by recency", () => {
    const arranged = arrangeOwn(list, own(5, ["f", "c"]));
    expect(ids(arranged.order)).toEqual(["f", "c", "a", "b", "d", "e", "g"]);
    expect(arranged.pinned).toEqual(["f", "c"]);
    expect(arranged.split).toBe(5);
  });

  it("skips the pins of playlists the list lacks, without forgetting them", () => {
    const layout = own(5, ["gone", "d"]);
    const arranged = arrangeOwn(list, layout);
    expect(arranged.pinned).toEqual(["d"]);
    expect(ids(arranged.order).slice(0, 2)).toEqual(["d", "a"]);
    expect(layout.pinned).toEqual(["gone", "d"]);
    // A list not loaded yet: nothing shows, every pin stays saved.
    expect(arrangeOwn([], layout)).toEqual({ order: [], pinned: [], split: 0 });
  });

  it("never puts the line above a pin, nor past the list", () => {
    expect(arrangeOwn(list, own(1, ["a", "b", "c"])).split).toBe(3);
    expect(arrangeOwn(list, own(0)).split).toBe(0);
    expect(arrangeOwn(list, own(50)).split).toBe(7);
  });

  it("lists the rows above the line and counts the rest under Show more", () => {
    const rest = ownRestRows(arrangeOwn(list, own(3)), false, []);
    expect(ids(rest.rows)).toEqual(["a", "b", "c"]);
    expect(rest).toMatchObject({ hidden: 4, hasMore: true });
    expect(ids(ownRestRows(arrangeOwn(list, own(3)), true, []).rows)).toHaveLength(7);
    expect(ownRestRows(arrangeOwn(list, own(7)), false, [])).toMatchObject({ hidden: 0, hasMore: false });
  });

  it("keeps the playlist played from, and the one open, listed in their place", () => {
    const rest = ownRestRows(arrangeOwn(list, own(2)), false, ["f", null, "d"]);
    expect(ids(rest.rows)).toEqual(["a", "b", "d", "f"]);
    expect(rest.hidden).toBe(3);
  });
});

describe("a playlist tree's line", () => {
  it("cuts a list at the line, keeping a held row listed in its place", () => {
    const order = ["a", "b", "c", "d", "e", "f"];
    expect(lineRows(order, 2, false, () => false)).toEqual({ rows: ["a", "b"], hidden: 4, hasMore: true });
    expect(lineRows(order, 2, false, (item) => item === "e")).toEqual({ rows: ["a", "b", "e"], hidden: 3, hasMore: true });
    expect(lineRows(order, 2, true, () => false).rows).toHaveLength(6);
    expect(lineRows(order, 9, false, () => false)).toEqual({ rows: order, hidden: 0, hasMore: false });
  });

  it("reads saved trees, defaulting the line to five", () => {
    expect(normalizeTree(undefined)).toEqual({ split: TREE_SPLIT, more: false });
    expect(normalizeTree({ split: 3, more: true })).toEqual({ split: 3, more: true });
    expect(normalizeTree({ split: -2 }).split).toBe(TREE_SPLIT);
    const prefs = normalizeSidebarLayout({ trees: { tidal: { split: 8 }, "Bad Key": { split: 1 } } });
    expect(prefs.trees).toEqual({ tidal: { split: 8, more: false } });
  });

  it("moves the tree's line and Show more, and Reset puts the line back, keeping Show more", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    expect(layout.tree("tidal")).toEqual({ split: 5, more: false });
    layout.setTreeSplit("tidal", 9);
    layout.setTreeMore("tidal", true);
    expect(storage.saved()).toMatchObject({ trees: { tidal: { split: 9, more: true } } });
    layout.reset();
    expect(layout.tree("tidal")).toEqual({ split: 5, more: true });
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
    expect(normalizeSidebarLayout(null)).toEqual({
      view: "stacked",
      keys: "both",
      hidden: [],
      open: null,
      expanded: null,
      pages: {},
      own: { split: 5, more: false, pinned: [] },
      ownAt: 0,
      ownHidden: false,
      trees: {},
      issueCount: true,
    });
    expect(normalizeSidebarLayout({ issueCount: false }).issueCount).toBe(false);
    expect(normalizeSidebarLayout({ issueCount: "no" }).issueCount).toBe(true);
    expect(normalizeSidebarLayout({ keys: "logo" }).keys).toBe("logo");
    expect(normalizeSidebarLayout({ keys: "icons" }).keys).toBe("both");
  });

  it("reads the playlists' place among the sources and their eye", () => {
    expect(normalizeSidebarLayout({ ownAt: 2, ownHidden: true })).toMatchObject({ ownAt: 2, ownHidden: true });
    // Not an integer of 0 or more: first, as before the playlists could move.
    for (const ownAt of [-1, 1.5, "1", null]) expect(normalizeSidebarLayout({ ownAt }).ownAt).toBe(0);
    expect(normalizeSidebarLayout({ ownHidden: "yes" }).ownHidden).toBe(false);
  });

  it("moves sections: the playlists among the sources, and the sources past them", () => {
    expect(sectionRows(["tidal", "local"], 0)).toEqual([OWN_SECTION, "tidal", "local"]);
    expect(sectionRows(["tidal", "local"], 9)).toEqual(["tidal", "local", OWN_SECTION]);
    // The playlists down one: between the two, the sources' order unchanged.
    expect(moveSection(["tidal", "local"], 0, 0, 1)).toEqual({ keys: ["tidal", "local"], ownAt: 1 });
    // A source moved up past the playlists takes their place before it.
    expect(moveSection(["tidal", "local"], 1, 2, 0)).toEqual({ keys: ["local", "tidal"], ownAt: 2 });
    // Hidden sources still count for the stored place, not for where it shows.
    expect(ownShownAt(["tidal", "local", "jelly"], ["tidal"], 2)).toBe(1);
    expect(ownShownAt(["tidal", "local"], [], 0)).toBe(0);
    // A new subset order goes into the full order around the sources the sidebar lacks.
    expect(applySubsetOrder(["tidal", "off", "local"], ["tidal", "local"], ["local", "tidal"])).toEqual(["local", "off", "tidal"]);
  });

  it("hides and shows the playlists, stores their place, and Reset shows them but keeps the place", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    layout.setOwnAt(2);
    layout.setOwnHidden(true);
    expect(storage.saved()).toMatchObject({ ownAt: 2, ownHidden: true });
    layout.reset();
    expect(layout.prefs.ownHidden).toBe(false);
    expect(layout.prefs.ownAt).toBe(2);
  });

  it("reads OxiTide playlists' line, Show more and pins", () => {
    expect(normalizeSidebarLayout({ own: { split: 2, more: true, pinned: ["a", "b", "a", 3, ""] } }).own).toEqual({
      split: 2,
      more: true,
      pinned: ["a", "b"],
    });
    expect(normalizeOwn({ split: 0 }).split).toBe(0);
    // Not an integer of 0 or more: the default five.
    for (const split of [-1, 2.5, "3", null, Number.NaN]) expect(normalizeOwn({ split }).split).toBe(OWN_SPLIT);
    expect(normalizeOwn({ more: "yes", pinned: "a" })).toEqual({ split: 5, more: false, pinned: [] });
    expect(normalizeOwn([])).toEqual({ split: 5, more: false, pinned: [] });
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
    expect(layout.pages("local", "local").split).toBe(LOCAL.split);
  });

  it("moves a page below the line and saves it", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    // Rows: albums artists tracks mixes folders tag-health | line
    layout.movePage("local", "local", 0, 6);
    expect(shownPages(layout.pages("local", "local"))).toEqual([
      "local-artists",
      "local-tracks",
      "local-mixes",
      "local-folders",
      "local-tag-health",
    ]);
    expect(morePages(layout.pages("local", "local"))).toEqual(["local-albums"]);
    expect(storage.saved()).toMatchObject({ pages: { local: { split: 5 } } });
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

  it("resets the pages and shows every source, keeping the view, its keys, the open source and Show more", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    layout.movePage("tidal", "tidal", 0, 8);
    layout.setMore("tidal", "tidal", true);
    layout.setHidden("local", true);
    layout.setView("switcher");
    layout.setKeys("logo");
    expect(storage.saved()).toMatchObject({ keys: "logo" });
    layout.setOpen("local");
    layout.reset();
    expect(layout.pages("tidal", "tidal")).toEqual({ order: [...TIDAL.keys], split: TIDAL.split, more: true });
    expect(layout.prefs.hidden).toEqual([]);
    expect(layout.prefs.view).toBe("switcher");
    expect(layout.prefs.keys).toBe("logo");
    expect(layout.prefs.open).toBe("local");
  });

  it("pins, unpins and moves the playlists' line, and saves them", () => {
    const storage = fakeStorage();
    const layout = createSidebarLayout(storage);
    layout.setPinned("a", true);
    layout.setPinned("b", true);
    layout.setPinned("a", true);
    layout.setOwnSplit(2);
    layout.setOwnMore(true);
    expect(storage.saved()).toMatchObject({ own: { split: 2, more: true, pinned: ["a", "b"] } });
    layout.setPinned("a", false);
    layout.setOwnSplit(-4);
    expect(layout.prefs.own).toEqual({ split: 0, more: true, pinned: ["b"] });
  });

  it("moves a pin among the ones shown, leaving a pin the list lacks in its place", () => {
    const layout = createSidebarLayout(fakeStorage({ [SIDEBAR_LAYOUT_KEY]: JSON.stringify({ own: { pinned: ["a", "gone", "b", "c"] } }) }));
    // The sidebar shows a, b, c: moving c to the top keeps "gone" saved.
    layout.movePin(["a", "b", "c"], 2, 0);
    expect(layout.prefs.own.pinned).toEqual(["c", "gone", "a", "b"]);
  });

  it("resets the playlists' line to five, keeping the pins and Show more", () => {
    const layout = createSidebarLayout(fakeStorage());
    layout.setPinned("a", true);
    layout.setOwnSplit(1);
    layout.setOwnMore(true);
    layout.reset();
    expect(layout.prefs.own).toEqual({ split: OWN_SPLIT, more: true, pinned: ["a"] });
  });

  it("has no pages for a kind without a catalog", () => {
    const layout = createSidebarLayout(fakeStorage());
    expect(layout.pages("jellyfin", "jellyfin")).toEqual({ order: [], split: 0, more: false });
  });
});
