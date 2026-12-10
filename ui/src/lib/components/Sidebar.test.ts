// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import type { SourceInfo } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { morePages, shownPages, sidebarLayout } from "../sidebarLayout.svelte";
import { sources } from "../sources.svelte";
import Sidebar from "./Sidebar.svelte";

const api = vi.hoisted(() => ({ setSourceOrder: vi.fn() }));
vi.mock("../api", () => ({ api }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

const layout = sidebarLayout();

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
} = {}) {
  const nav = { route, goto: vi.fn(), canBack: false, canForward: false } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
  };
  const collection = { root: [], error: null } as unknown as CollectionTree;
  render(Sidebar, {
    nav,
    rail: false,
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
  layout.setMore("tidal", "tidal", false);
  layout.setOpen("tidal");
  sources.apply([source("tidal"), source("local")]);
  api.setSourceOrder.mockReset();
});

afterEach(() => {
  cleanup();
  sources.apply([]);
});

describe("Sidebar sources: one open at a time", () => {
  it("shows the open source's pages above the line and folds the rest under Show more", async () => {
    setup();
    expect(tidalPages()).toEqual(["Feed", "Playlists", "Albums", "Tracks", "Save for Later"]);
    await fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    expect(tidalPages()).toHaveLength(8);
    expect(screen.getByRole("button", { name: "Show less" })).toBeTruthy();
    expect(layout.pages("tidal", "tidal").more).toBe(true);
  });

  it("opens a source from its name, closing the other", async () => {
    setup();
    const local = screen.getByRole("button", { name: "Local" });
    expect(local.getAttribute("aria-expanded")).toBe("false");
    await fireEvent.click(local);
    expect(local.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("button", { name: t("route.folders") })).toBeTruthy();
    expect(tidalPages()).not.toContain("Feed");
    expect(layout.prefs.open).toBe("local");
  });

  it("opens the source of the page shown", () => {
    setup({ route: { name: "album", id: "local:abc" } });
    expect(screen.getByRole("button", { name: "Local" }).getAttribute("aria-expanded")).toBe("true");
    expect(layout.prefs.open).toBe("local");
  });

  it("shows the record on the source playing, and names it", () => {
    setup({ nowSource: "local", playing: true });
    const local = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "Local", status: t("nav.source.playing") }) });
    expect(local.querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("playing");
    expect(local.querySelector(".np-mark")).toBeTruthy();
    const tidal = screen.getByRole("button", { name: "TIDAL" });
    expect(tidal.querySelector("[data-marker]")?.getAttribute("data-marker")).toBe("none");
    expect(tidal.querySelector(".np-mark")).toBeNull();
  });

  it("keeps the record while paused, and says paused", () => {
    setup({ nowSource: "local", playing: false });
    const local = screen.getByRole("button", { name: t("nav.sourceWithStatus", { source: "Local", status: t("nav.source.paused") }) });
    expect(local.querySelector(".np-mark")).toBeTruthy();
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
    // The move shows at once, before the backend answers.
    const rows = [...document.querySelectorAll("[data-source-row]")].map((row) => row.getAttribute("data-source-row"));
    expect(rows).toEqual(["local", "tidal"]);
    await vi.waitFor(() => expect(sources.list.map((entry) => entry.key)).toEqual(["local", "tidal"]));
  });

  it("puts a refused reorder back and reports it", async () => {
    api.setSourceOrder.mockRejectedValue(new Error("nope"));
    const { onError } = setup();
    await startArranging();
    await fireEvent.keyDown(document.querySelector<HTMLElement>('[data-source-row="tidal"]')!, { key: "ArrowDown", altKey: true });
    await vi.waitFor(() => expect(onError).toHaveBeenCalled());
    await tick();
    const rows = [...document.querySelectorAll("[data-source-row]")].map((row) => row.getAttribute("data-source-row"));
    expect(rows).toEqual(["tidal", "local"]);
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
});
