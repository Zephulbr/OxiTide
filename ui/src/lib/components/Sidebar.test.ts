// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import type { CollectionEntry, OxitidePlaylist, SourceInfo } from "../api";
import { appearance } from "../appearance.svelte";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { dragDrop, dragSource } from "../dragDrop.svelte";
import { t } from "../i18n.svelte";
import { menu } from "../menu.svelte";
import type { Nav } from "../nav.svelte";
import { oxitidePlaylists } from "../oxitidePlaylists.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { playSource } from "../playSource.svelte";
import { morePages, shownPages, sidebarLayout } from "../sidebarLayout.svelte";
import { sources } from "../sources.svelte";
import Sidebar from "./Sidebar.svelte";

const api = vi.hoisted(() => ({
  setSourceOrder: vi.fn(),
  setPlaySource: vi.fn(async () => {}),
  // Owned playlists draw a collage from their first tracks.
  getPlaylistTracksPage: vi.fn(async () => ({ items: [], total: 0 })),
  setSidebarRecordSize: vi.fn(async () => {}),
  setSidebarRecordFade: vi.fn(async () => {}),
}));
vi.mock("../api", () => ({ api }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

const layout = sidebarLayout();

/// A TIDAL playlist at the root, and a folder that holds it.
const late = { kind: "playlist", uuid: "late", title: "Late Night", owned: false, numberOfTracks: 12 } as CollectionEntry;
const folder = { kind: "folder", id: "f1", name: "Evenings", totalNumberOfItems: 1 } as CollectionEntry;

function source(key: "tidal" | "local"): SourceInfo {
  return {
    key,
    kind: key,
    name: key === "tidal" ? "TIDAL" : "Local",
    state: "ready",
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

function setup({
  route = { name: "home" } as Record<string, unknown>,
  nowSource = null as string | null,
  playing = false,
  onError = vi.fn(),
  root = [] as CollectionEntry[],
  expanded = [] as string[],
  rail = false,
} = {}) {
  const nav = { route, goto: vi.fn(), canBack: false, canForward: false } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
  };
  const collection = {
    root,
    error: "",
    children: (id: string) => (id === "f1" ? [late] : null),
    isExpanded: (id: string) => expanded.includes(id),
    isLoading: () => false,
  } as unknown as CollectionTree;
  render(Sidebar, {
    nav,
    rail,
    onToggleRail: () => {},
    collection,
    playlistActions: {} as PlaylistActions,
    actions: {} as CollectionActions,
    nowSource,
    playing,
    onError,
  });
  return { nav, onError };
}

/// TIDAL's page labels in the sidebar, in DOM order.
function tidalPages(): string[] {
  const names = ["Feed", "Playlists", "Albums", "Tracks", "Save for Later", "Mixes & Radio", "Profiles", "Purchases"];
  return screen
    .queryAllByRole("button")
    .map((b) => b.getAttribute("aria-label") ?? "")
    .filter((label) => names.includes(label));
}

/// Gives a sortable list a real geometry: 36px rows on a 38px pitch.
function layOut(list: Element) {
  [...list.querySelectorAll<HTMLElement>(":scope > [data-slot]")].forEach((slot, i) => {
    slot.getBoundingClientRect = () => ({ top: i * 38, bottom: i * 38 + 36, height: 36 }) as DOMRect;
  });
}

function pointer(type: string, target: EventTarget, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: 10, clientY: y, button: 0 });
  Object.defineProperty(event, "pointerType", { value: "mouse" });
  target.dispatchEvent(event);
}

async function startArranging() {
  await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.title") }));
  await tick();
}

beforeAll(() => {
  // jsdom has no Web Animations; the sources' glide and the markers' transitions need them.
  Element.prototype.animate ??= function () {
    return { cancel() {}, finish() {}, finished: Promise.resolve(), playState: "finished" } as unknown as Animation;
  };
  Element.prototype.getAnimations ??= () => [];
});

beforeEach(() => {
  layout.reset();
  layout.setView("stacked");
  layout.setKeys("both");
  layout.setMore("tidal", "tidal", false);
  layout.setOpen("tidal", []);
  for (const id of layout.prefs.own.pinned) layout.setPinned(id, false);
  layout.setOwnMore(false);
  layout.setTreeMore("tidal", false);
  // Reset keeps the playlists' place: first again.
  layout.setOwnAt(0);
  sources.apply([source("tidal"), source("local")]);
  api.setSourceOrder.mockReset();
});

afterEach(() => {
  cleanup();
  sources.apply([]);
});

describe("the sidebar's top row", () => {
  it("holds back and forward beside the wordmark, before the collapse button", async () => {
    const { nav } = setup();
    const top = document.querySelector(".top")!;
    const back = screen.getByRole("button", { name: t("nav.back") });
    const forward = screen.getByRole("button", { name: t("nav.forward") });
    expect(top.contains(back) && top.contains(forward)).toBe(true);
    expect([...top.querySelectorAll("button")].map((b) => b.getAttribute("aria-label"))).toEqual([
      t("nav.back"),
      t("nav.forward"),
      t("nav.collapseSidebar"),
    ]);
    expect(document.querySelector(".history")).toBeNull();
    // Nothing to go back to yet.
    expect((back as HTMLButtonElement).disabled).toBe(true);
    cleanup();
    render(Sidebar, {
      nav: { ...nav, canBack: true, back: vi.fn() } as unknown as Nav,
      rail: false,
      onToggleRail: () => {},
      collection: { root: [], error: "", children: () => null, isExpanded: () => false, isLoading: () => false } as unknown as CollectionTree,
      playlistActions: {} as PlaylistActions,
      actions: {} as CollectionActions,
    });
    const again = screen.getByRole("button", { name: t("nav.back") }) as HTMLButtonElement;
    expect(again.disabled).toBe(false);
  });

  it("leaves them out of the rail", () => {
    setup({ rail: true });
    expect(screen.queryByRole("button", { name: t("nav.back") })).toBeNull();
  });
});

describe("Sidebar sources: each expands on its own", () => {
  it("shows the open source's pages above the line and folds the rest under Show more", async () => {
    setup();
    expect(tidalPages()).toEqual(["Feed", "Playlists", "Albums", "Tracks", "Save for Later"]);
    await fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    expect(tidalPages()).toHaveLength(8);
    expect(screen.getByRole("button", { name: "Show less" })).toBeTruthy();
    expect(layout.pages("tidal", "tidal").more).toBe(true);
  });

  it("expands a source from its name, leaving the other open", async () => {
    setup();
    const local = screen.getByRole("button", { name: "Local" });
    expect(local.getAttribute("aria-expanded")).toBe("false");
    await fireEvent.click(local);
    expect(local.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: t("route.folders") })).toBeTruthy();
    expect(screen.getByRole("button", { name: "TIDAL" }).getAttribute("aria-expanded")).toBe("true");
    expect(tidalPages()).toContain("Feed");
    expect(layout.prefs.open).toBe("local");
  });

  it("collapses only the source clicked, and expands it again", async () => {
    setup();
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    const tidal = screen.getByRole("button", { name: "TIDAL" });
    await fireEvent.click(tidal);
    expect(tidal.getAttribute("aria-expanded")).toBe("false");
    expect(tidalPages()).not.toContain("Feed");
    expect(screen.getByRole("button", { name: "Local" }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: t("route.folders") })).toBeTruthy();
    await fireEvent.click(tidal);
    expect(tidal.getAttribute("aria-expanded")).toBe("true");
    expect(layout.prefs.expanded).toEqual(["local", "tidal"]);
  });

  it("gives each Stacked name a chevron, turned while open, and none to the Switcher's or rail's keys", async () => {
    setup();
    const tidal = screen.getByRole("button", { name: "TIDAL" });
    const local = screen.getByRole("button", { name: "Local" });
    expect(tidal.lastElementChild?.classList.contains("chev")).toBe(true);
    expect(local.querySelector(".chev")?.getAttribute("aria-hidden")).toBe("true");
    expect(tidal.classList.contains("open")).toBe(true);
    expect(local.classList.contains("open")).toBe(false);
    cleanup();
    layout.setView("switcher");
    setup();
    expect(document.querySelector(".chev")).toBeNull();
    cleanup();
    setup({ rail: true });
    expect(document.querySelector(".chev")).toBeNull();
  });

  it("lets both sources close", async () => {
    setup();
    await fireEvent.click(screen.getByRole("button", { name: "TIDAL" }));
    expect(screen.getByRole("button", { name: "TIDAL" }).getAttribute("aria-expanded")).toBe("false");
    expect(screen.getByRole("button", { name: "Local" }).getAttribute("aria-expanded")).toBe("false");
    expect(layout.prefs.expanded).toEqual([]);
  });

  it("opens the source of the page shown, beside the one already open", () => {
    setup({ route: { name: "album", id: "local:abc" } });
    expect(screen.getByRole("button", { name: "Local" }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: "TIDAL" }).getAttribute("aria-expanded")).toBe("true");
    expect(layout.prefs.open).toBe("local");
  });

  it("colours the playing source's icon instead of hiding it, and names it", () => {
    setup({ nowSource: "local", playing: true });
    const local = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "Local", status: t("nav.source.playing") }) });
    expect(local.querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("playing");
    expect(local.querySelector("[data-marker] .icon.playing svg")).toBeTruthy();
    // Never app.css's global lit-edge panel class, which draws a box.
    expect(local.querySelector("[data-marker] .lit")).toBeNull();
    expect(local.querySelector(".np-mark")).toBeNull();
    const tidal = screen.getByRole("button", { name: "TIDAL" });
    expect(tidal.querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("none");
    expect(tidal.querySelector("[data-marker] .icon svg")).toBeTruthy();
    expect(tidal.querySelector(".icon.playing")).toBeNull();
  });

  it("keeps the icon coloured while paused, and says paused", () => {
    setup({ nowSource: "local", playing: false });
    const local = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "Local", status: t("nav.source.paused") }) });
    expect(local.querySelector(".icon.playing")).toBeTruthy();
  });

  describe("one record in the sidebar", () => {
    const road: OxitidePlaylist = { id: "oxitide:road", name: "Road", description: "", created_at: 0, updated_at: 0, count: 3, covers: [] };
    const playingFrom = (id: string) =>
      playSource.restore({ kind: "playlist", name: "", route: { name: "playlist", id }, track_ids: [] });
    const marker = (name: string) =>
      screen.getByRole("button", { name }).querySelector("[data-marker]")?.getAttribute("data-marker");
    const rowName = (playlist: string) =>
      t("nav.playlistWithStatus", { playlist, status: t("nav.source.playing") });
    const playingName = (source: string) => t("nav.sourceWithStatus", { source, status: t("nav.source.playing") });

    afterEach(() => {
      playSource.restore(null);
      oxitidePlaylists.drop("oxitide:road");
    });

    it("puts the record at a listed TIDAL row's end, and TIDAL's logo stays coloured", async () => {
      playingFrom("late");
      setup({ nowSource: "tidal", playing: true, root: [late] });
      const row = screen.getByRole("button", { name: rowName("Late Night") });
      // At the row's end (2026-12-18), no longer over the cover.
      expect(row.querySelector(".row-mark .np-mark")).toBeTruthy();
      expect(row.querySelector(".thumb .np-mark")).toBeNull();
      // The logo's colour is no record (2026-12-18): TIDAL keeps it, and the record shows once.
      expect(marker(playingName("TIDAL"))).toBe("playing");
      expect(document.querySelectorAll(".np-mark")).toHaveLength(1);
      // Collapsing TIDAL hides its tree; TIDAL still shows that it plays.
      await fireEvent.click(screen.getByRole("button", { name: playingName("TIDAL") }));
      expect(screen.queryByRole("button", { name: rowName("Late Night") })).toBeNull();
      expect(marker(playingName("TIDAL"))).toBe("playing");
    });

    it("draws the record at the size and fade Settings picked", async () => {
      playingFrom("late");
      setup({ nowSource: "tidal", playing: true, root: [late] });
      const mark = () => screen.getByRole("button", { name: rowName("Late Night") }).querySelector(".row-mark");
      // Large (the cover's height) with the long fade by default.
      expect(mark()?.classList.contains("medium")).toBe(false);
      expect(mark()?.classList.contains("held")).toBe(false);
      try {
        await appearance.setSidebarRecordSize("medium");
        await appearance.setSidebarRecordFade("medium");
        await tick();
        expect(mark()?.classList.contains("medium")).toBe(true);
        expect(mark()?.classList.contains("held")).toBe(true);
      } finally {
        await appearance.setSidebarRecordSize("large");
        await appearance.setSidebarRecordFade("long");
      }
    });

    it("shows no record while the row sits in a closed folder, TIDAL's logo coloured", () => {
      playingFrom("late");
      setup({ nowSource: "tidal", playing: true, root: [folder] });
      expect(marker(playingName("TIDAL"))).toBe("playing");
      expect(document.querySelector(".np-mark")).toBeNull();
    });

    it("puts it on the row once its folder is open", () => {
      playingFrom("late");
      setup({ nowSource: "tidal", playing: true, root: [folder], expanded: ["f1"] });
      expect(screen.getByRole("button", { name: rowName("Late Night") }).querySelector(".row-mark .np-mark")).toBeTruthy();
      expect(marker(playingName("TIDAL"))).toBe("playing");
    });

    it("puts it on an OxiTide playlist row whatever source is open", () => {
      oxitidePlaylists.apply(road);
      playingFrom("oxitide:road");
      layout.setOpen("local");
      setup({ nowSource: "local", playing: true });
      expect(screen.getByRole("button", { name: rowName("Road") }).querySelector(".row-mark .np-mark")).toBeTruthy();
      expect(marker(playingName("Local"))).toBe("playing");
    });

    it("colours a Switcher key's logo while it plays, and puts the work ring after it", async () => {
      sources.apply([source("tidal"), { ...source("local"), activity: { kind: "scanning", done: 1, total: 4 } }]);
      layout.setView("switcher");
      setup({ nowSource: "tidal", playing: true });
      const [tidal, local] = screen.getAllByRole("tab");
      // Both, the default: the name over the logo; the logo takes the accent, never a record.
      expect(tidal.querySelector(".key-face")?.classList.contains("playing")).toBe(true);
      expect(tidal.querySelector(".key-face")?.getAttribute("data-shows")).toBe("both");
      expect(tidal.querySelector(".key-word .key-name")?.textContent).toBe("TIDAL");
      expect(tidal.querySelector(".key-logo svg")).not.toBeNull();
      expect(tidal.querySelector(".np-mark")).toBeNull();
      expect(local.querySelector(".key-face")?.classList.contains("playing")).toBe(false);
      expect(local.querySelector(".key-logo .key-badge [data-marker]")?.getAttribute("data-marker")).toBe("work");
      // 48px keys with both; Logo or Name alone makes the track compact.
      expect(tidal.closest(".keys")?.classList.contains("compact")).toBe(false);
      layout.setKeys("logo");
      await tick();
      expect(tidal.querySelector(".key-name")).toBeNull();
      expect(tidal.closest(".keys")?.classList.contains("compact")).toBe(true);
      layout.setKeys("name");
      await tick();
      expect(tidal.querySelector(".key-logo")).toBeNull();
      expect(local.querySelector(".key-word .key-badge [data-marker]")?.getAttribute("data-marker")).toBe("work");
    });

    it("keeps it on the source key in the rail", () => {
      oxitidePlaylists.apply(road);
      playingFrom("oxitide:road");
      setup({ nowSource: "tidal", playing: true, rail: true, root: [late] });
      // The rail key's logo takes the accent (2026-12-17): no record there, and it does not move.
      const key = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "TIDAL", status: t("nav.source.playing") }) });
      expect(key.querySelector(".rail-logo")?.classList.contains("playing")).toBe(true);
      expect(key.querySelector(".rail-logo")?.classList.contains("lifted")).toBe(false);
      expect(marker(t("nav.sourceWithStatus", { source: "TIDAL", status: t("nav.source.playing") }))).toBe("none");
    });

    it("puts a rail key's work ring centred under its logo, which moves up for it", () => {
      sources.apply([source("tidal"), { ...source("local"), activity: { kind: "scanning", done: 1, total: 4 } }]);
      setup({ rail: true });
      const key = screen.getByRole("button", { name: /^Local/ });
      expect(key.querySelector(".rail-logo.lifted svg")).not.toBeNull();
      expect(key.querySelector(".rail-under [data-marker]")?.getAttribute("data-marker")).toBe("work");
      expect(key.querySelector(".key-name")).toBeNull();
    });
  });

  it("shows the Switcher as a tab list, its pages under the row", async () => {
    layout.setView("switcher");
    setup();
    const tabs = screen.getAllByRole("tab");
    expect(tabs.map((tab) => tab.getAttribute("aria-label"))).toEqual(["TIDAL", "Local"]);
    expect(tabs[0].getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tabpanel").contains(screen.getByRole("button", { name: "Feed" }))).toBe(true);
    await fireEvent.keyDown(tabs[0], { key: "ArrowRight" });
    await tick();
    expect(layout.prefs.open).toBe("local");
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Local");
    expect(screen.getByRole("button", { name: t("route.folders") })).toBeTruthy();
  });
});

describe("OxiTide playlists: the line and pins", () => {
  /// Seven playlists, `List 0` the most recently changed (the backend's order).
  const lists = Array.from(
    { length: 7 },
    (_, i): OxitidePlaylist => ({ id: `oxitide:p${i}`, name: `List ${i}`, description: "", created_at: 0, updated_at: 0, count: i, covers: [] }),
  );
  /// The store puts each applied playlist first, so the last applied leads.
  const load = () => [...lists].reverse().forEach((p) => oxitidePlaylists.apply(p));
  const group = () => screen.getByRole("group", { name: t("nav.oxitidePlaylists") });
  const shown = () => [...group().querySelectorAll<HTMLElement>("button")].map((row) => row.title);
  const row = (name: string) => group().querySelector<HTMLElement>(`button[title="${name}"]`)!;

  afterEach(() => {
    for (const p of lists) oxitidePlaylists.drop(p.id);
    playSource.restore(null);
    menu.close(false);
  });

  it("shows five, pinned first with a pin, and folds the rest under Show more with their count", async () => {
    load();
    layout.setPinned("oxitide:p6", true);
    setup();
    expect(shown()).toEqual(["List 6", "List 0", "List 1", "List 2", "List 3"]);
    // The pin ends a pinned row; the cover stays the playlist's.
    expect(row("List 6").querySelector(".pin-mark svg")?.innerHTML).toContain("M12 17v5");
    expect(row("List 0").querySelector(".pin-mark")).toBeNull();
    const more = screen.getByRole("button", { name: t("nav.own.showMore", { count: 2 }) });
    expect(more.getAttribute("aria-expanded")).toBe("false");
    expect(more.textContent).toContain("2");
    await fireEvent.click(more);
    expect(shown()).toHaveLength(7);
    expect(layout.prefs.own.more).toBe(true);
    expect(more.getAttribute("aria-expanded")).toBe("true");
  });

  it("shows every pin even past the line, which then sits under them", () => {
    load();
    layout.setOwnSplit(1);
    for (const id of ["oxitide:p5", "oxitide:p4", "oxitide:p3"]) layout.setPinned(id, true);
    setup();
    expect(shown()).toEqual(["List 5", "List 4", "List 3"]);
    // Pinning leaves the saved line where it was.
    expect(layout.prefs.own.split).toBe(1);
  });

  it("pins and unpins a playlist from its row's menu", async () => {
    load();
    setup();
    await fireEvent.contextMenu(row("List 4"));
    const items = menu.open?.items ?? [];
    expect(items.map((item) => item.id)).toEqual(["open", "pin", "arrange-sidebar"]);
    expect(items[1]).toMatchObject({ label: t("nav.own.pin"), icon: "pin" });
    items[1].run();
    await tick();
    expect(layout.prefs.own.pinned).toEqual(["oxitide:p4"]);
    expect(shown()[0]).toBe("List 4");
    menu.close(false);
    await fireEvent.contextMenu(row("List 4"));
    expect(menu.open?.items[1]).toMatchObject({ label: t("nav.own.unpin"), icon: "pin-off" });
  });

  it("keeps the playlist played from listed past the line, holding the record", () => {
    load();
    playSource.restore({ kind: "playlist", name: "", route: { name: "playlist", id: "oxitide:p6" }, track_ids: [] });
    setup({ nowSource: "local", playing: true });
    expect(shown()).toEqual(["List 0", "List 1", "List 2", "List 3", "List 4", "List 6"]);
    const playingRow = screen.getByRole("button", {
      name: t("nav.playlistWithStatus", { playlist: "List 6", status: t("nav.source.playing") }),
    });
    expect(playingRow.querySelector(".row-mark .np-mark")).toBeTruthy();
    // Local's logo stays coloured (2026-12-18); the row alone has the record.
    const local = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "Local", status: t("nav.source.playing") }) });
    expect(local.querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("playing");
    expect(screen.getByRole("button", { name: t("nav.own.showMore", { count: 1 }) })).toBeTruthy();
  });

  it("ends a pinned row in its pin (shown on hover and focus, its place kept) and an unpinned one in nothing", () => {
    load();
    layout.setPinned("oxitide:p6", true);
    setup();
    expect(row("List 6").querySelector(".end .pin-mark")).not.toBeNull();
    // Nothing at an unpinned row's end, so its name keeps the width.
    expect(row("List 0").querySelector(".end")).toBeNull();
  });

  it("keeps the playlist open as the page listed past the line", () => {
    load();
    setup({ route: { name: "playlist", id: "oxitide:p5" } });
    expect(shown()).toContain("List 5");
    expect(row("List 5").getAttribute("aria-current")).toBe("page");
  });

  it("keeps the pins of a list that has not loaded yet", async () => {
    layout.setPinned("oxitide:p3", true);
    setup();
    expect(oxitidePlaylists.loaded).toBe(false);
    expect(shown()).toEqual([]);
    expect(layout.prefs.own.pinned).toEqual(["oxitide:p3"]);
    load();
    await tick();
    expect(shown()[0]).toBe("List 3");
    expect(layout.prefs.own.pinned).toEqual(["oxitide:p3"]);
  });

  it("lists pinned playlists first in the rail's menu", async () => {
    load();
    layout.setPinned("oxitide:p2", true);
    setup({ rail: true });
    await fireEvent.click(screen.getByRole("button", { name: t("nav.oxitidePlaylists") }));
    const items = menu.open?.items ?? [];
    expect(items[0]).toMatchObject({ label: "List 2", icon: "pin" });
    expect(items[1]).toMatchObject({ label: "List 0", icon: "list-music" });
  });

  it("opens Show more when a dragged track rests on it", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    const elementFromPoint = document.elementFromPoint;
    try {
      load();
      setup();
      const source = document.createElement("div");
      document.body.append(source);
      const handle = dragSource(source, () => ({ kind: "tracks", tracks: [] }));
      const more = screen.getByRole("button", { name: t("nav.own.showMore", { count: 2 }) });
      document.elementFromPoint = vi.fn(() => more);
      pointer("pointerdown", source, 0);
      const move = new MouseEvent("pointermove", { bubbles: true, clientX: 30, clientY: 30 });
      Object.defineProperty(move, "pointerType", { value: "mouse" });
      window.dispatchEvent(move);
      vi.advanceTimersByTime(300);
      expect(layout.prefs.own.more).toBe(false);
      vi.advanceTimersByTime(300);
      expect(layout.prefs.own.more).toBe(true);
      dragDrop.cancel();
      pointer("pointerup", window, 30);
      vi.runOnlyPendingTimers();
      handle.destroy();
      source.remove();
    } finally {
      document.elementFromPoint = elementFromPoint;
      vi.useRealTimers();
    }
  });

  describe("in Arrange sidebar", () => {
    const line = () => document.querySelector<HTMLElement>('[data-own-row="line"]')!;
    const arrangeRows = () =>
      [...screen.getByRole("list", { name: t("nav.oxitidePlaylists") }).querySelectorAll("li")].map((li) =>
        li.querySelector('[data-own-row="line"]') ? "|" : (li.querySelector(".name")?.textContent ?? ""),
      );
    /// The playlists are a section among the sources (2026-12-17): opening it shows their pins
    /// and line.
    const openOwnSection = async () => {
      await fireEvent.click(document.querySelector<HTMLElement>('[data-source-row="@own"]')!);
      await tick();
    };

    it("puts its bar above the playlists' section, which opens to their pins and line", async () => {
      load();
      layout.setPinned("oxitide:p6", true);
      setup();
      await startArranging();
      const bar = document.querySelector(".arrange-bar")!;
      const section = document.querySelector<HTMLElement>('[data-source-row="@own"]')!;
      expect(bar.compareDocumentPosition(section) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(section.title).toBe(t("nav.oxitidePlaylists"));
      expect(section.textContent).toContain(t("nav.arrange.ownSection"));
      expect(document.activeElement?.getAttribute("aria-label")).toBe(t("nav.arrange.doneLabel"));
      expect(screen.queryByRole("button", { name: t("picker.newPlaylist") })).toBeNull();
      expect(section.getAttribute("aria-expanded")).toBe("false");
      await openOwnSection();
      expect(section.getAttribute("aria-expanded")).toBe("true");
      // How it works is the (i)'s tip, which every draggable row is described by.
      expect(line().getAttribute("aria-describedby")).toBe("arrange-tip");
      expect(arrangeRows()).toEqual(["List 6", "List 0", "List 1", "List 2", "List 3", "|", "List 4", "List 5"]);
      // The rule under the shared pages holds the one way in, the pencil; Arrange's bar took it.
      expect(screen.queryByRole("button", { name: t("nav.arrange.title") })).toBeNull();
    });

    it("moves the line with Alt+Up/Down, never above a pin, and Reset keeps the pins", async () => {
      load();
      layout.setPinned("oxitide:p6", true);
      setup();
      await startArranging();
      await openOwnSection();
      await fireEvent.keyDown(line(), { key: "ArrowDown", altKey: true });
      await tick();
      expect(layout.prefs.own.split).toBe(6);
      expect(document.activeElement).toBe(line());
      for (let i = 0; i < 8; i++) {
        await fireEvent.keyDown(line(), { key: "ArrowUp", altKey: true });
        await tick();
      }
      expect(layout.prefs.own.split).toBe(1);
      expect(arrangeRows().slice(0, 2)).toEqual(["List 6", "|"]);
      await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.resetLabel") }));
      expect(layout.prefs.own).toMatchObject({ split: 5, pinned: ["oxitide:p6"] });
    });

    it("pins with a row's toggle and reorders pins only among the pins", async () => {
      load();
      layout.setPinned("oxitide:p6", true);
      setup();
      await startArranging();
      await openOwnSection();
      const toggle = screen.getByRole("button", { name: t("nav.own.pinNamed", { playlist: "List 2" }) });
      expect(toggle.getAttribute("aria-pressed")).toBe("false");
      await fireEvent.click(toggle);
      expect(layout.prefs.own.pinned).toEqual(["oxitide:p6", "oxitide:p2"]);
      expect(screen.getByRole("button", { name: t("nav.own.unpinNamed", { playlist: "List 2" }) }).getAttribute("aria-pressed")).toBe("true");
      // Unpinned rows have no grip to move them.
      expect(document.querySelector('[data-own-row="oxitide:p0"]')).toBeNull();
      const second = document.querySelector<HTMLElement>('[data-own-row="oxitide:p2"]')!;
      await fireEvent.keyDown(second, { key: "ArrowDown", altKey: true });
      expect(layout.prefs.own.pinned).toEqual(["oxitide:p6", "oxitide:p2"]);
      await fireEvent.keyDown(second, { key: "ArrowUp", altKey: true });
      await tick();
      expect(layout.prefs.own.pinned).toEqual(["oxitide:p2", "oxitide:p6"]);
    });

    it("drags the line to the bottom to show every playlist", async () => {
      load();
      setup();
      await startArranging();
      await openOwnSection();
      layOut(screen.getByRole("list", { name: t("nav.oxitidePlaylists") }));
      // The line is row 5 (y 190..226); drag it down past every playlist.
      pointer("pointerdown", line(), 200);
      pointer("pointermove", window, 250);
      pointer("pointermove", window, 600);
      await tick();
      pointer("pointerup", window, 600);
      await tick();
      expect(layout.prefs.own.split).toBe(7);
    });

    it("ends with Esc from the playlists and puts the focus back on the pencil", async () => {
      load();
      setup();
      await startArranging();
      await openOwnSection();
      await fireEvent.keyDown(line(), { key: "Escape" });
      await tick();
      expect(document.querySelector(".arrange-bar")).toBeNull();
      expect(document.activeElement?.getAttribute("aria-label")).toBe(t("nav.arrange.title"));
    });
  });
});

describe("TIDAL's playlist tree: the line", () => {
  /// Seven TIDAL playlists, T1 to T7 (the mocked view sorts A to Z).
  const tidalLists = Array.from(
    { length: 7 },
    (_, i) => ({ kind: "playlist", uuid: `t${i + 1}`, title: `T${i + 1}`, owned: true, numberOfTracks: 3 }) as CollectionEntry,
  );
  const treeRows = () =>
    [...document.querySelectorAll<HTMLElement>("#source-pages-tidal .tree button.row")].map((row) => row.title);
  const playingFrom = (id: string) =>
    playSource.restore({ kind: "playlist", name: "", route: { name: "playlist", id }, track_ids: [] });
  const tidalPlaying = t("nav.sourceWithStatus", { source: "TIDAL", status: t("nav.source.playing") });

  afterEach(() => playSource.restore(null));

  it("shows five top-level entries and folds the rest under Show more, with their count", async () => {
    setup({ root: tidalLists });
    expect(treeRows()).toEqual(["T1", "T2", "T3", "T4", "T5"]);
    const more = screen.getByRole("button", { name: t("nav.tree.showMore", { count: 2 }) });
    expect(more.querySelector(".more-count")?.textContent).toBe("2");
    // A size, not a to-do.
    expect(more.querySelector(".todo")).toBeNull();
    await fireEvent.click(more);
    expect(treeRows()).toHaveLength(7);
    expect(layout.tree("tidal").more).toBe(true);
  });

  it("counts a folder as one, and keeps the playlist played from listed past the line, holding the record", () => {
    playingFrom("t7");
    setup({ root: [folder, ...tidalLists], nowSource: "tidal", playing: true });
    expect(treeRows()).toEqual(["Evenings", "T1", "T2", "T3", "T4", "T7"]);
    expect(
      screen
        .getByRole("button", { name: t("nav.playlistWithStatus", { playlist: "T7", status: t("nav.source.playing") }) })
        .querySelector(".row-mark .np-mark"),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: tidalPlaying }).querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("playing");
  });

  it("keeps the folder holding the playlist played from; the row has the record once it is open", () => {
    layout.setTreeSplit("tidal", 0);
    playingFrom("late");
    setup({ root: [...tidalLists, folder], nowSource: "tidal", playing: true });
    expect(treeRows()).toEqual(["Evenings"]);
    expect(screen.getByRole("button", { name: tidalPlaying })).toBeTruthy();
    expect(document.querySelector(".np-mark")).toBeNull();
    cleanup();
    setup({ root: [...tidalLists, folder], nowSource: "tidal", playing: true, expanded: ["f1"] });
    expect(treeRows()).toEqual(["Evenings", "Late Night"]);
    expect(document.querySelectorAll(".row-mark .np-mark")).toHaveLength(1);
    expect(screen.getByRole("button", { name: tidalPlaying }).querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("playing");
  });

  it("opens Show more when a dragged track rests on it", () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    const elementFromPoint = document.elementFromPoint;
    try {
      setup({ root: tidalLists });
      const source = document.createElement("div");
      document.body.append(source);
      const handle = dragSource(source, () => ({ kind: "tracks", tracks: [] }));
      const more = screen.getByRole("button", { name: t("nav.tree.showMore", { count: 2 }) });
      document.elementFromPoint = vi.fn(() => more);
      pointer("pointerdown", source, 0);
      const move = new MouseEvent("pointermove", { bubbles: true, clientX: 30, clientY: 30 });
      Object.defineProperty(move, "pointerType", { value: "mouse" });
      window.dispatchEvent(move);
      vi.advanceTimersByTime(600);
      expect(layout.tree("tidal").more).toBe(true);
      dragDrop.cancel();
      pointer("pointerup", window, 30);
      vi.runOnlyPendingTimers();
      handle.destroy();
      source.remove();
    } finally {
      document.elementFromPoint = elementFromPoint;
      vi.useRealTimers();
    }
  });

  it("arranges the line with TIDAL's pages, and Reset puts it back at five", async () => {
    setup({ root: tidalLists });
    await startArranging();
    const list = screen.getByRole("list", { name: t("nav.sourcePlaylists", { source: "TIDAL" }) });
    expect([...list.querySelectorAll("li")].map((li) => (li.querySelector('[data-tree-row="line"]') ? "|" : li.textContent?.trim()))).toEqual([
      "T1",
      "T2",
      "T3",
      "T4",
      "T5",
      "|",
      "T6",
      "T7",
    ]);
    const line = list.querySelector<HTMLElement>('[data-tree-row="line"]')!;
    await fireEvent.keyDown(line, { key: "ArrowDown", altKey: true });
    await tick();
    expect(layout.tree("tidal").split).toBe(6);
    expect(document.activeElement?.getAttribute("data-tree-row")).toBe("line");
    await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.resetLabel") }));
    expect(layout.tree("tidal").split).toBe(5);
  });
});

describe("Arrange sidebar", () => {
  it("arranges the open source's pages with the keyboard: Alt+Down moves one below the line", async () => {
    const { nav } = setup();
    await startArranging();
    expect(document.activeElement?.getAttribute("aria-label")).toBe(t("nav.arrange.doneLabel"));
    const later = document.querySelector<HTMLElement>('[data-page-row="later"]')!;
    // A page in arrange mode never navigates.
    await fireEvent.click(later);
    expect(nav.goto).not.toHaveBeenCalled();
    await fireEvent.keyDown(later, { key: "ArrowDown", altKey: true });
    await tick();
    expect(morePages(layout.pages("tidal", "tidal"))[0]).toBe("later");
    expect(document.activeElement).toBe(document.querySelector('[data-page-row="later"]'));
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await tick();
    expect(screen.queryByRole("list", { name: t("nav.sources") })).toBeNull();
    expect(tidalPages()).toEqual(["Feed", "Playlists", "Albums", "Tracks"]);
    // Focus returns to the way in.
    expect(document.activeElement?.getAttribute("aria-label")).toBe(t("nav.arrange.title"));
  });

  it("drags the line to the top to put every page under Show more", async () => {
    setup();
    await startArranging();
    layOut(document.querySelector(".pages")!);
    const line = document.querySelector<HTMLElement>('[data-page-row="line"]')!;
    // The line is row 5 (y 190..226); drag it up past every page.
    pointer("pointerdown", line, 200);
    pointer("pointermove", window, 150);
    pointer("pointermove", window, 0);
    await tick();
    pointer("pointerup", window, 0);
    await tick();
    expect(shownPages(layout.pages("tidal", "tidal"))).toEqual([]);
  });

  it("moves a source with Alt+Down and writes the sources' order", async () => {
    api.setSourceOrder.mockResolvedValue([source("local"), source("tidal")]);
    setup();
    await startArranging();
    const tidal = document.querySelector<HTMLElement>('[data-source-row="tidal"]')!;
    await fireEvent.keyDown(tidal, { key: "ArrowDown", altKey: true });
    await tick();
    expect(api.setSourceOrder).toHaveBeenCalledWith(["local", "tidal"]);
    // The move shows at once, before the backend answers; the playlists keep their place, first.
    const rows = [...document.querySelectorAll("[data-source-row]")].map((row) => row.getAttribute("data-source-row"));
    expect(rows).toEqual(["@own", "local", "tidal"]);
    await vi.waitFor(() => expect(sources.list.map((entry) => entry.key)).toEqual(["local", "tidal"]));
  });

  it("explains arranging in an (i) tip: hover or focus shows it, a click keeps it, Esc and a click elsewhere close it", async () => {
    setup();
    await startArranging();
    const info = screen.getByRole("button", { name: t("nav.arrange.tipLabel") });
    const tip = document.getElementById("arrange-tip")!;
    expect(info.getAttribute("aria-controls")).toBe("arrange-tip");
    // Hidden, but in the document: the rows' description.
    expect(tip.hidden).toBe(true);
    expect(tip.textContent).toBe(t("nav.arrange.tip"));
    expect(document.querySelector('[data-source-row="tidal"]')?.getAttribute("aria-describedby")).toBe("arrange-tip");
    await fireEvent.pointerEnter(info);
    expect(tip.hidden).toBe(false);
    expect(info.getAttribute("aria-expanded")).toBe("true");
    await fireEvent.pointerLeave(info);
    expect(tip.hidden).toBe(true);
    // A click keeps it open after the pointer leaves.
    await fireEvent.click(info);
    await fireEvent.pointerLeave(info);
    expect(tip.hidden).toBe(false);
    // Esc closes the tip first, and leaves Arrange open.
    await fireEvent.keyDown(info, { key: "Escape" });
    expect(tip.hidden).toBe(true);
    expect(document.querySelector(".arrange-bar")).not.toBeNull();
    await fireEvent.focus(info);
    expect(tip.hidden).toBe(false);
    // A second click closes it, even while the (i) keeps the focus.
    await fireEvent.click(info);
    await fireEvent.click(info);
    expect(tip.hidden).toBe(true);
    await fireEvent.click(info);
    expect(tip.hidden).toBe(false);
    await fireEvent.pointerDown(document.body);
    expect(tip.hidden).toBe(true);
  });

  it("moves OxiTide's playlists among the sources without writing the sources' order", async () => {
    setup();
    await startArranging();
    const own = () => document.querySelector<HTMLElement>('[data-source-row="@own"]')!;
    await fireEvent.keyDown(own(), { key: "ArrowDown", altKey: true });
    await tick();
    expect(layout.prefs.ownAt).toBe(1);
    expect(api.setSourceOrder).not.toHaveBeenCalled();
    expect([...document.querySelectorAll("[data-source-row]")].map((row) => row.getAttribute("data-source-row"))).toEqual([
      "tidal",
      "@own",
      "local",
    ]);
    expect(document.activeElement).toBe(own());
    // Stacked at rest shows them there: after TIDAL's block, before Local's.
    await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.doneLabel") }));
    await tick();
    const blocks = [...document.querySelectorAll("[data-source-key]")].map((block) => block.getAttribute("data-source-key"));
    expect(blocks).toEqual(["tidal", "@own", "local"]);
  });

  it("hides OxiTide's playlists at rest with their eye", async () => {
    oxitidePlaylists.apply({ id: "oxitide:road", name: "Road", description: "", created_at: 0, updated_at: 0, count: 3, covers: [] });
    setup();
    expect(screen.getByText("Road")).toBeTruthy();
    await startArranging();
    const eye = screen.getByRole("button", { name: t("nav.arrange.showSource", { source: t("nav.oxitidePlaylists") }) });
    await fireEvent.click(eye);
    expect(layout.prefs.ownHidden).toBe(true);
    await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.doneLabel") }));
    await tick();
    expect(screen.queryByText("Road")).toBeNull();
    // The pencil stays on the first rule.
    expect(screen.getByRole("button", { name: t("nav.arrange.title") })).toBeTruthy();
    oxitidePlaylists.drop("oxitide:road");
  });

  it("puts a refused reorder back and reports it", async () => {
    api.setSourceOrder.mockRejectedValue(new Error("nope"));
    const { onError } = setup();
    await startArranging();
    await fireEvent.keyDown(document.querySelector<HTMLElement>('[data-source-row="tidal"]')!, { key: "ArrowDown", altKey: true });
    await vi.waitFor(() => expect(onError).toHaveBeenCalled());
    await tick();
    const rows = [...document.querySelectorAll("[data-source-row]")].map((row) => row.getAttribute("data-source-row"));
    expect(rows).toEqual(["@own", "tidal", "local"]);
  });

  it("hides a source from the sidebar with its eye, without turning it off", async () => {
    setup();
    await startArranging();
    const eye = screen.getByRole("button", { name: t("nav.arrange.showSource", { source: "Local" }) });
    expect(eye.getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(eye);
    expect(eye.getAttribute("aria-pressed")).toBe("false");
    await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.doneLabel") }));
    await tick();
    expect(screen.queryByRole("button", { name: "Local" })).toBeNull();
    expect(sources.get("local")?.state).toBe("ready");
  });

  it("picks the Switcher, and Reset puts the pages back", async () => {
    layout.movePage("tidal", "tidal", 0, 8);
    setup();
    await startArranging();
    await fireEvent.click(screen.getByRole("radio", { name: t("nav.arrange.switcher") }));
    expect(layout.prefs.view).toBe("switcher");
    await fireEvent.click(screen.getByRole("button", { name: t("nav.arrange.resetLabel") }));
    expect(shownPages(layout.pages("tidal", "tidal"))).toEqual(["feed", "playlists", "albums", "tracks", "later"]);
  });

  it("picks what the Switcher's keys show, only while the Switcher is picked", async () => {
    setup();
    await startArranging();
    expect(screen.queryByRole("radiogroup", { name: t("nav.arrange.keys") })).toBeNull();
    await fireEvent.click(screen.getByRole("radio", { name: t("nav.arrange.switcher") }));
    const keys = screen.getByRole("radiogroup", { name: t("nav.arrange.keys") });
    expect([...keys.querySelectorAll("[role=radio]")].map((radio) => radio.textContent?.trim())).toEqual([
      t("nav.arrange.keysLogo"),
      t("nav.arrange.keysName"),
      t("nav.arrange.keysBoth"),
    ]);
    expect(screen.getByRole("radio", { name: t("nav.arrange.keysBoth") }).getAttribute("aria-checked")).toBe("true");
    await fireEvent.click(screen.getByRole("radio", { name: t("nav.arrange.keysLogo") }));
    expect(layout.prefs.keys).toBe("logo");
    // Back to Stacked, the pick goes and the choice is kept.
    await fireEvent.click(screen.getByRole("radio", { name: t("nav.arrange.stacked") }));
    expect(screen.queryByRole("radiogroup", { name: t("nav.arrange.keys") })).toBeNull();
    expect(layout.prefs.keys).toBe("logo");
  });
});
