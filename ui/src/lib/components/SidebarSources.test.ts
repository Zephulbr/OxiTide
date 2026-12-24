// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import type { SourceInfo } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import { menu } from "../menu.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { arrangeRequest } from "../shellRequests.svelte";
import { sidebarLayout } from "../sidebarLayout.svelte";
import { sources } from "../sources.svelte";
import ContextMenu from "./ContextMenu.svelte";
import Sidebar from "./Sidebar.svelte";

vi.mock("../api", () => ({ api: {} }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

const layout = sidebarLayout();

function source(key: "tidal" | "local", state: SourceInfo["state"], message?: string): SourceInfo {
  return {
    key,
    kind: key,
    name: key === "tidal" ? "TIDAL" : "Local",
    state,
    message,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

function setup(route: Record<string, unknown> = { name: "home" }, rail = false) {
  const nav = {
    route,
    goto: vi.fn(),
    canBack: false,
    canForward: false,
  } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
  const collection = { root: [], error: null } as unknown as CollectionTree;
  render(Sidebar, {
    nav,
    rail,
    onToggleRail: () => {},
    collection,
    playlistActions: {} as PlaylistActions,
    actions: {} as CollectionActions,
  });
  return nav;
}

/// The accessible names of the sidebar's buttons, in document order.
function labels(): string[] {
  return screen.queryAllByRole("button").map((b) => b.getAttribute("aria-label") ?? "").filter(Boolean);
}

/// A source's name in the sidebar (Stacked): a disclosure button.
function head(name: string): HTMLElement {
  return screen.getByRole("button", { name: new RegExp(`^${name}`) });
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
  // No saved choice: the first source shown is open.
  layout.setOpen("none");
});

afterEach(() => {
  cleanup();
  sources.apply([]);
});

describe("asked to arrange (the Welcome screen's button)", () => {
  it("starts Arrange sidebar, once", async () => {
    sources.apply([source("tidal", "ready"), source("local", "ready")]);
    setup();
    expect(labels()).toContain(t("nav.arrange.title"));
    arrangeRequest.ask();
    const done = await screen.findByRole("button", { name: t("nav.arrange.doneLabel") });
    expect(arrangeRequest.pending).toBe(false);
    await fireEvent.click(done);
    expect(labels()).toContain(t("nav.arrange.title"));
  });

  it("waits while the sidebar is a rail", async () => {
    setup({ name: "home" }, true);
    arrangeRequest.ask();
    await Promise.resolve();
    expect(arrangeRequest.pending).toBe(true);
    cleanup();
    setup();
    expect(await screen.findByRole("button", { name: t("nav.arrange.doneLabel") })).toBeTruthy();
  });
});

describe("the playlist tree's buttons", () => {
  // With the app's own menu host, which closes an open menu on the press before the click.
  it.each(["nav.playlistViewLabel", "nav.newPlaylistOrFolder"] as const)("%s closes its menu on the second press", async (key) => {
    sources.apply([source("tidal", "ready")]);
    setup();
    render(ContextMenu, { menu });
    const user = userEvent.setup();
    const button = screen.getByRole("button", { name: t(key) });
    await user.click(button);
    expect(menu.open?.opener).toBe(button);
    await user.click(button);
    expect(menu.open).toBeNull();
    await user.click(button);
    expect(menu.open?.opener).toBe(button);
    menu.close(false);
  });
});

describe("the sidebar's sources", () => {
  it("shows TIDAL's pages as they were before any source is known", () => {
    setup();
    expect(labels()).toEqual(expect.arrayContaining([t("route.home"), t("route.explore"), t("route.feed")]));
    expect(screen.queryByRole("button", { name: /^Local/ })).toBeNull();
  });

  it("lists the sources in their order, the first one open", () => {
    sources.apply([source("local", "ready"), source("tidal", "ready")]);
    setup();
    const local = head("Local");
    const tidal = head("TIDAL");
    expect(local.compareDocumentPosition(tidal) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(local.getAttribute("aria-expanded")).toBe("true");
    expect(tidal.getAttribute("aria-expanded")).toBe("false");
    for (const name of [t("route.albums"), t("route.artists"), t("route.tracks"), t("route.folders")]) {
      expect(labels()).toContain(name);
    }
    // TIDAL is closed: one row, none of its pages.
    expect(labels()).not.toContain(t("route.feed"));
  });

  it("keeps the shared pages above the sources", () => {
    sources.apply([source("tidal", "ready"), source("local", "ready")]);
    setup();
    const names = labels();
    expect(names.indexOf(t("route.home"))).toBeLessThan(names.indexOf(t("route.history")));
    expect(names.indexOf(t("route.settings"))).toBeLessThan(names.indexOf(t("route.feed")));
  });

  it("hides a disabled source's section, and keeps Home for the other sources", () => {
    sources.apply([source("tidal", "disabled"), source("local", "ready")]);
    setup();
    const names = labels();
    expect(screen.queryByRole("button", { name: /^TIDAL/ })).toBeNull();
    expect(names).not.toContain(t("route.feed"));
    // Home holds every source's shelves (V2-D11), and Explore every source's search.
    expect(names).toContain(t("route.home"));
    expect(names).toContain(t("route.explore"));
    expect(names).toContain(t("route.albums"));
    expect(names).toContain(t("route.history"));
    expect(names).toContain(t("route.settings"));
  });

  it("offers one set-up entry while Local has no folders, and opens Settings from it", async () => {
    sources.apply([source("local", "needs_setup")]);
    const nav = setup();
    expect(labels()).not.toContain(t("route.albums"));
    await fireEvent.click(screen.getByRole("button", { name: t("nav.local.setUp") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
  });

  it("names an unavailable source's state beside its name, and keeps its pages", () => {
    sources.apply([source("local", "unavailable")]);
    setup();
    expect(screen.getByText(t("nav.source.unavailable"))).toBeTruthy();
    expect(labels()).toContain(t("route.albums"));
  });

  it("names an error beside the source, with the detail in its name and tooltip", () => {
    sources.apply([source("local", "error", "disk gone")]);
    setup();
    const status = t("source.state.withMessage", { state: t("nav.source.error"), message: "disk gone" });
    expect(head("Local").getAttribute("aria-label")).toBe(t("nav.sourceWithStatus", { source: "Local", status }));
    expect(screen.getByText(t("nav.source.error")).getAttribute("title")).toBe("disk gone");
    expect(labels()).toContain(t("route.tracks"));
  });

  it("shows a scan's progress beside Local's name, and fills its ring", () => {
    sources.apply([{ ...source("local", "ready"), activity: { kind: "scanning", done: 3, total: 10 } }]);
    setup();
    const text = t("source.activity.scanningPercent", { progress: 0.3 });
    expect(screen.getByText(text)).toBeTruthy();
    const marker = head("Local").querySelector<HTMLElement>("[data-marker]");
    expect(marker?.getAttribute("data-marker")).toBe("work");
    expect(marker?.querySelector<HTMLElement>(".ring")?.style.getPropertyValue("--marker-progress")).toBe("0.3");
  });

  it("opens a Local page with its route, and Folders stays active on a folder", async () => {
    sources.apply([source("local", "ready")]);
    const nav = setup({ name: "local-folder", id: "f1", label: "Jazz" });
    const folders = screen.getByRole("button", { name: t("route.folders") });
    expect(folders.getAttribute("aria-current")).toBe("page");
    await fireEvent.click(folders);
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-folders" });
  });

  it("folds each source to a small key in the rail, the open one on the plate, its pages in a flyout", async () => {
    sources.apply([source("tidal", "ready"), source("local", "ready")]);
    const nav = setup({ name: "local-folder", id: "f1", label: "Jazz" }, true);
    expect(labels()).not.toContain(t("route.albums"));
    const key = screen.getByRole("button", { name: "Local" });
    expect(key.getAttribute("aria-haspopup")).toBe("menu");
    expect(key.querySelector("[data-plate]")).toBeTruthy();
    expect(screen.getByRole("button", { name: "TIDAL" }).querySelector("[data-plate]")).toBeNull();
    await fireEvent.click(key);
    const flyout = screen.getByRole("menu", { name: t("nav.sourcePages", { source: "Local" }) });
    const folders = screen.getByRole("menuitem", { name: t("route.folders") });
    expect(flyout.contains(folders)).toBe(true);
    expect(folders.getAttribute("aria-current")).toBe("page");
    // From the keyboard (a click with no pointer detail) the flyout takes the focus.
    expect(flyout.contains(document.activeElement)).toBe(true);
    await fireEvent.click(screen.getByRole("menuitem", { name: t("route.tracks") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-tracks" });
    expect(screen.queryByRole("menu")).toBeNull();
  });
});
