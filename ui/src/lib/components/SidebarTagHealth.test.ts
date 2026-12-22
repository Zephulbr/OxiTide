// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import type { SourceInfo, SourceState } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import { menu } from "../menu.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { sidebarLayout } from "../sidebarLayout.svelte";
import { sources } from "../sources.svelte";
import { tagHealth } from "../tagHealth.svelte";
import { issue, report } from "../tagHealthFixtures";
import Sidebar from "./Sidebar.svelte";

const mocks = vi.hoisted(() => ({ api: { localTagHealth: vi.fn() } }));

vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  api: mocks.api,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

function local(state: SourceState): SourceInfo {
  return {
    key: "local",
    kind: "local",
    name: "Local",
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function setup(rail = false) {
  const nav = { route: { name: "home" }, goto: vi.fn(), canBack: false, canForward: false } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
  };
  render(Sidebar, {
    nav,
    rail,
    onToggleRail: () => {},
    collection: { root: [], error: null } as unknown as CollectionTree,
    playlistActions: {} as PlaylistActions,
    actions: {} as CollectionActions,
  });
  return nav;
}

/// Local's source state and the report it answers, read by the store the sidebar shows.
async function withReport(issues: number, state: SourceState = "ready") {
  const found = report({
    issues: Array.from({ length: issues }, (_, index) => issue("missing_title", `Folder ${index}`)),
  });
  mocks.api.localTagHealth.mockResolvedValue(found);
  sources.apply([local(state)]);
  tagHealth.start();
  await tagHealth.refresh();
  await settle();
}

const layout = sidebarLayout();

beforeEach(() => {
  vi.clearAllMocks();
  layout.reset();
  layout.setMore("local", "local", false);
  layout.setIssueCount(true);
  layout.setOpen("local", ["local"]);
});
afterEach(() => {
  cleanup();
  menu.close(false);
  sources.apply([]);
});

describe("the sidebar's Tag health entry", () => {
  it("sits in Local's group and opens the page", async () => {
    await withReport(0);
    const nav = setup();
    await fireEvent.click(screen.getByRole("button", { name: t("route.tagHealth") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-tag-health" });
  });

  it("shows the issue count as a to-do, and names it in one sentence for a screen reader", async () => {
    await withReport(3);
    setup();
    const entry = screen.getByRole("button", { name: t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 3 }) });
    // A to-do, not a size: the warning dot's class, the number at full strength.
    expect(entry.querySelector(".todo")?.textContent).toBe("3");
    expect(entry.getAttribute("title")).toBe(entry.getAttribute("aria-label"));
  });

  it("shows no count when nothing is wrong", async () => {
    await withReport(0);
    setup();
    const entry = screen.getByRole("button", { name: t("route.tagHealth") });
    expect(entry.querySelector(".todo")).toBeNull();
  });

  it("lists the entry in Local's flyout in the rail, with its count", async () => {
    await withReport(2);
    setup(true);
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    const entry = screen.getByRole("menuitem", { name: t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 2 }) });
    expect(entry.querySelector(".todo")?.textContent).toBe("2");
  });

  it("moves the count onto Show more while Tag health is under the line", async () => {
    await withReport(3);
    // Rows: albums artists tracks mixes folders tag-health | line: Tag health goes under it.
    layout.movePage("local", "local", 5, 6);
    setup();
    const named = t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 3 });
    expect(screen.queryByRole("button", { name: named })).toBeNull();
    const more = screen.getByRole("button", { name: t("nav.showMoreIssues", { label: t("route.tagHealth"), count: 3 }) });
    expect(more.querySelector(".todo")?.textContent).toBe("3");
    await fireEvent.click(more);
    // Open, Tag health carries it again and Show less has none.
    expect(more.querySelector(".todo")).toBeNull();
    expect(more.getAttribute("aria-label")).toBeNull();
    expect(screen.getByRole("button", { name: t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 3 }) })).toBeTruthy();
  });

  it("shows nothing on a closed source", async () => {
    await withReport(3);
    setup();
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    expect(screen.getByRole("button", { name: "Local" }).getAttribute("aria-expanded")).toBe("false");
    expect(document.querySelector(".todo")).toBeNull();
  });

  it("hides the count from Tag health's menu everywhere in the sidebar, and shows it again", async () => {
    await withReport(3);
    setup();
    await fireEvent.contextMenu(screen.getByRole("button", { name: new RegExp(t("route.tagHealth")) }));
    const hide = menu.open?.items ?? [];
    expect(hide.map((item) => item.label)).toEqual([t("nav.tagHealth.hideCount")]);
    hide[0].run();
    menu.close(false);
    await tick();
    expect(layout.prefs.issueCount).toBe(false);
    expect(screen.getByRole("button", { name: t("route.tagHealth") }).querySelector(".todo")).toBeNull();
    // Under the line too: Show more keeps its plain name.
    layout.movePage("local", "local", 5, 6);
    await tick();
    expect(document.querySelector(".todo")).toBeNull();
    expect(screen.getByRole("button", { name: t("nav.showMore") })).toBeTruthy();
    layout.setMore("local", "local", true);
    await tick();
    await fireEvent.contextMenu(screen.getByRole("button", { name: t("route.tagHealth") }));
    expect(menu.open?.items[0].label).toBe(t("nav.tagHealth.showCount"));
    menu.open?.items[0].run();
    menu.close(false);
    await tick();
    expect(layout.prefs.issueCount).toBe(true);
  });

  it("hides it in the rail's flyout too", async () => {
    await withReport(2);
    layout.setIssueCount(false);
    setup(true);
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    const entry = screen.getByRole("menuitem", { name: t("route.tagHealth") });
    expect(entry.querySelector(".todo")).toBeNull();
  });

  it("is hidden with Local, and while Local has no folders", async () => {
    await withReport(2, "disabled");
    setup();
    expect(screen.queryByRole("button", { name: t("route.tagHealth") })).toBeNull();
    cleanup();
    sources.apply([local("needs_setup")]);
    setup();
    expect(screen.queryByRole("button", { name: new RegExp(t("route.tagHealth")) })).toBeNull();
  });
});
