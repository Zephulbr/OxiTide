// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Nav, type Layer } from "./nav.svelte";
import { hrefFor } from "./routes";

let nav: Nav;
let stop: () => void;

/// jsdom answers `history.go` and Back in a later task, as a browser does. An answer can bring the next step in line, so
/// this waits until none has come for a while.
const settle = async () => {
  let answers = 0;
  const count = () => (answers += 1);
  window.addEventListener("popstate", count);
  for (let seen = -1; seen !== answers; ) {
    seen = answers;
    await new Promise((done) => setTimeout(done, 30));
  }
  window.removeEventListener("popstate", count);
};
const back = async () => {
  history.back();
  await settle();
};
const stateLayers = () => (history.state as { layers?: string[] } | null)?.layers ?? [];
const pages = () => nav.pages.map((page) => hrefFor(page.route));
/// Another page load of the same entry.
const reload = () => {
  stop();
  nav = new Nav();
  stop = nav.start();
};

beforeEach(() => {
  history.pushState(null, "", "#/history");
  history.pushState(null, "", "#/home");
  nav = new Nav();
  stop = nav.start();
});

afterEach(async () => {
  await settle();
  stop();
});

describe("Back", () => {
  it("closes one layer at a time, then the page", async () => {
    nav.go("#/album/1");
    nav.show("player");
    nav.show("panel");
    nav.show("sheet");
    expect(nav.open).toEqual(["player", "panel", "sheet"]);
    await back();
    expect(nav.open).toEqual(["player", "panel"]);
    await back();
    expect(nav.open).toEqual(["player"]);
    await back();
    expect(nav.open).toEqual([]);
    expect(pages()).toEqual(["#/album/1"]);
    await back();
    expect(pages()).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it("comes to the page that was there, not to a new one", async () => {
    nav.go("#/artist/7");
    const artist = nav.top;
    nav.go("#/album/1");
    nav.go("#/artist/8");
    await back();
    await back();
    expect(nav.top).toBe(artist);
    expect(pages()).toEqual(["#/artist/7"]);
  });

  it("finds no dead step where a layer was closed by hand", async () => {
    nav.go("#/album/1");
    nav.show("player");
    nav.show("sheet");
    await settle();
    nav.close("sheet");
    nav.close("player");
    expect(nav.open).toEqual([]);
    await settle();
    expect(location.hash).toBe("#/album/1");
    await back();
    expect(location.hash).toBe("#/home");
  });

  it("is what the page's own key does", async () => {
    nav.go("#/album/1");
    nav.go("#/artist/7");
    nav.show("player");
    nav.back();
    expect(nav.open).toEqual([]);
    nav.back();
    expect(pages()).toEqual(["#/album/1"]);
    nav.back();
    expect(pages()).toEqual([]);
    nav.back();
    await settle();
    expect(location.hash).toBe("#/home");
    expect(nav.tab).toBe("home");
  });

  it("goes forward again to a page and to the player", async () => {
    nav.go("#/album/1");
    nav.show("player");
    await back();
    await back();
    expect(pages()).toEqual([]);
    history.forward();
    await settle();
    expect(pages()).toEqual(["#/album/1"]);
    history.forward();
    await settle();
    expect(nav.open).toEqual(["player"]);
  });
});

describe("layers", () => {
  it("take what lies over them along", async () => {
    nav.show("player");
    nav.show("panel");
    nav.show("sheet");
    await settle();
    nav.close("panel");
    expect(nav.open).toEqual(["player"]);
    await settle();
    expect(stateLayers()).toEqual(["player"]);
  });

  it("cope with a change while the last one is on its way", async () => {
    nav.show("player");
    await settle();
    nav.close("player");
    nav.show("player");
    nav.show("sheet");
    nav.close("sheet");
    nav.show("panel");
    expect(nav.open).toEqual(["player", "panel"]);
    await settle();
    expect(nav.open).toEqual(["player", "panel"]);
    expect(stateLayers()).toEqual(["player", "panel"]);
    await back();
    await back();
    expect(nav.open).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it("open once", async () => {
    nav.show("player");
    nav.show("player");
    await settle();
    await back();
    expect(nav.open).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it("make way for a page opened from the player, and Back leads to the page before", async () => {
    nav.go("#/album/1");
    nav.show("player");
    nav.show("sheet");
    await settle();
    nav.go("#/artist/7");
    expect(nav.open).toEqual([]);
    await settle();
    expect(location.hash).toBe("#/artist/7");
    await back();
    expect(pages()).toEqual(["#/album/1"]);
    expect(nav.open).toEqual([]);
  });

  it("just close for the page that is already there", async () => {
    nav.go("#/album/1");
    nav.show("player");
    nav.go("#/album/1");
    await settle();
    expect(nav.open).toEqual([]);
    expect(pages()).toEqual(["#/album/1"]);
    await back();
    expect(pages()).toEqual([]);
  });
});

describe("tabs", () => {
  it("are no step of Back", async () => {
    nav.toTab("#/library");
    nav.go("#/foryou");
    expect([nav.tab, nav.feed]).toEqual(["home", "foryou"]);
    expect(location.hash).toBe("#/foryou");
    await back();
    expect(location.hash).toBe("#/history");
  });

  it("close everything over them", async () => {
    nav.go("#/album/1");
    nav.go("#/artist/7");
    nav.show("player");
    await settle();
    nav.toTab("#/library");
    expect([nav.tab, pages(), nav.open]).toEqual(["library", [], []]);
    await settle();
    expect(location.hash).toBe("#/library");
    expect([nav.tab, pages()]).toEqual(["library", []]);
    await back();
    expect(location.hash).toBe("#/history");
  });

  it("stay under a page, and are there again after it", async () => {
    nav.toTab("#/library");
    nav.go("#/album/1");
    expect(nav.tab).toBe("library");
    await back();
    expect([nav.tab, pages()]).toEqual(["library", []]);
  });

  it("have one for browsing and search", () => {
    nav.go("#/search");
    expect(nav.tab).toBe("explore");
    expect(location.hash).toBe("#/explore");
  });
});

describe("a reload", () => {
  it.each<[Layer[], Layer[]]>([
    [["player", "panel"], ["player", "panel"]],
    [["player", "sheet"], ["player"]],
    [["sheet"], []],
  ])("over %j has %j open, and Back has no dead step", async (was, now) => {
    nav.go("#/album/1");
    for (const layer of was) nav.show(layer);
    reload();
    expect(nav.open).toEqual(now);
    await settle();
    expect(nav.open).toEqual(now);
    for (let left = now.length; left > 0; left -= 1) {
      expect(nav.open).toHaveLength(left);
      await back();
    }
    expect([nav.open, pages()]).toEqual([[], ["#/album/1"]]);
    await back();
    expect(location.hash).toBe("#/home");
  });

  it("on a page keeps the tab under it, and the way back to it", async () => {
    nav.toTab("#/mixes");
    nav.go("#/mix/abc");
    nav.go("#/album/1");
    reload();
    expect([nav.tab, nav.feed, pages()]).toEqual(["home", "mixes", ["#/album/1"]]);
    nav.toTab("#/library");
    await settle();
    expect(location.hash).toBe("#/library");
    await back();
    expect(location.hash).toBe("#/history");
  });

  it("loads the page before again when Back reaches it", async () => {
    nav.go("#/album/1");
    nav.go("#/album/2");
    reload();
    await back();
    expect(pages()).toEqual(["#/album/1"]);
    await back();
    expect(pages()).toEqual([]);
  });

  it("reads nothing into a state it did not write", () => {
    stop();
    for (const state of [null, 3, "player", { layers: "player" }, { layers: [1, "nope"] }, { key: "x", depth: "1" }]) {
      history.replaceState(state, "");
      nav = new Nav();
      stop = nav.start();
      expect([nav.open, pages(), nav.tab]).toEqual([[], [], "home"]);
      stop();
    }
  });
});

describe("an address", () => {
  const open = (hash: string) => {
    stop();
    history.pushState(null, "", hash);
    nav = new Nav();
    stop = nav.start();
  };

  it.each([
    ["#/now", ["player"]],
    ["#/queue", ["player", "panel"]],
  ])("%s opens the player over Home", async (hash, layers) => {
    open(hash);
    expect([nav.tab, nav.open, location.hash]).toEqual(["home", layers, "#/home"]);
    for (const _ of layers) await back();
    expect([nav.open, location.hash]).toEqual([[], "#/home"]);
  });

  it("of a page has the tab it belongs to under it, for the page's own Back", async () => {
    open("#/local/tracks");
    expect([nav.tab, pages()]).toEqual(["library", ["#/local/tracks"]]);
    nav.back();
    await settle();
    expect([nav.tab, pages(), location.hash]).toEqual(["library", [], "#/library"]);
  });

  it("typed over a page counts as one more", async () => {
    nav.go("#/album/1");
    location.hash = "/artist/7";
    await settle();
    expect(pages()).toEqual(["#/album/1", "#/artist/7"]);
    await back();
    expect(pages()).toEqual(["#/album/1"]);
    nav.go("#/artist/8");
    nav.toTab("#/library");
    await settle();
    await back();
    expect(location.hash).toBe("#/history");
  });

  it("that means nothing is Home", () => {
    open("#/album/%E0%A4%A");
    expect([nav.tab, pages(), location.hash]).toEqual(["home", [], "#/home"]);
  });
});
