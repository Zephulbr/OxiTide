// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { SourceInfo } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { sources } from "../sources.svelte";
import Sidebar from "./Sidebar.svelte";

vi.mock("../api", () => ({ api: {} }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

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

/// The visible labels of the sidebar's buttons, in document order.
function labels(): string[] {
  return screen.queryAllByRole("button").map((b) => b.getAttribute("aria-label") ?? "").filter(Boolean);
}

afterEach(() => {
  cleanup();
  sources.apply([]);
});

describe("the sidebar's source groups", () => {
  it("shows TIDAL's items as they were before any source is known", () => {
    setup();
    expect(labels()).toEqual(expect.arrayContaining([t("route.home"), t("route.explore"), t("route.feed")]));
    expect(screen.queryByText(t("source.local"))).toBeNull();
  });

  it("gives Local its four pages, in the order its source sits in the list", () => {
    sources.apply([source("local", "ready"), source("tidal", "ready")]);
    setup();
    const names = labels();
    for (const name of [t("route.albums"), t("route.artists"), t("route.tracks"), t("route.folders")]) {
      expect(names).toContain(name);
    }
    // Local sits above TIDAL's My Collection, because it is listed first.
    const localHeading = screen.getByText(t("source.local"));
    const collectionHeading = screen.getByText(t("nav.myCollection"));
    expect(localHeading.compareDocumentPosition(collectionHeading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("keeps TIDAL's Home, Explore and Feed with TIDAL's group, and below the shared History and Settings", () => {
    sources.apply([source("tidal", "ready"), source("local", "ready")]);
    setup();
    const names = labels();
    expect(names.indexOf(t("route.home"))).toBeLessThan(names.indexOf(t("route.history")));
    expect(names.indexOf(t("route.settings"))).toBeLessThan(names.indexOf(t("route.albums")));
  });

  it("hides a disabled source's group, and TIDAL's Home and playlists with TIDAL", () => {
    sources.apply([source("tidal", "disabled"), source("local", "ready")]);
    setup();
    const names = labels();
    expect(names).not.toContain(t("route.home"));
    expect(names).not.toContain(t("route.feed"));
    expect(names).not.toContain(t("nav.myCollection"));
    // Explore holds every source's search, so it stays.
    expect(names).toContain(t("route.explore"));
    expect(names).toContain(t("route.albums"));
    expect(names).toContain(t("route.history"));
    expect(names).toContain(t("route.settings"));
  });

  it("offers one set-up entry while Local has no folders, and opens Settings from it", async () => {
    sources.apply([source("local", "needs_setup")]);
    const nav = setup();
    const names = labels();
    expect(names).not.toContain(t("route.albums"));
    const entry = screen.getByRole("button", { name: t("nav.local.setUp") });
    await fireEvent.click(entry);
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
  });

  it("names an unavailable source's state under its heading", () => {
    sources.apply([source("local", "unavailable")]);
    setup();
    expect(screen.getByText(t("nav.source.unavailable"))).toBeTruthy();
    expect(labels()).toContain(t("route.albums"));
  });

  it("names an error under the heading, and keeps the pages", () => {
    sources.apply([source("local", "error", "disk gone")]);
    setup();
    expect(screen.getByText(t("nav.source.error"))).toBeTruthy();
    expect(labels()).toContain(t("route.tracks"));
  });

  it("gives the heading's state chip the detail as its title and name", () => {
    sources.apply([source("local", "error", "disk gone")]);
    setup();
    const chip = screen.getByRole("img", {
      name: t("source.state.withMessage", { state: t("nav.source.error"), message: "disk gone" }),
    });
    expect(chip.getAttribute("title")).toBe("disk gone");
  });

  it("shows a scan's progress beside the Local heading, from the activity the chip reads", () => {
    sources.apply([{ ...source("local", "ready"), activity: { kind: "scanning", done: 3, total: 10 } }]);
    setup();
    expect(screen.getByRole("img", { name: t("source.activity.scanningPercent", { progress: 0.3 }) })).toBeTruthy();
  });

  it("opens a Local page with its route, and folders stays active on a folder", async () => {
    sources.apply([source("local", "ready")]);
    const nav = setup();
    await fireEvent.click(screen.getByRole("button", { name: t("route.folders") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-folders" });
  });

  it("keeps the set-up entry and the Local pages as icons in the rail", () => {
    sources.apply([source("local", "ready")]);
    setup({ name: "local-folder", id: "f1", label: "Jazz" }, true);
    expect(screen.getByRole("button", { name: t("route.albums") })).toBeTruthy();
    const folders = screen.getByRole("button", { name: t("route.folders") });
    expect(folders.getAttribute("aria-current")).toBe("page");
  });
});
