// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { SourceInfo, SourceState } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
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

beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  cleanup();
  sources.apply([]);
});

describe("the sidebar's Tag health entry", () => {
  it("sits in Local's group and opens the page", async () => {
    await withReport(0);
    const nav = setup();
    await fireEvent.click(screen.getByRole("button", { name: t("route.tagHealth") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-tag-health" });
  });

  it("shows the issue count, and names it in one sentence for a screen reader", async () => {
    await withReport(3);
    setup();
    const entry = screen.getByRole("button", { name: t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 3 }) });
    expect(entry.textContent).toContain("3");
    expect(entry.getAttribute("title")).toBe(entry.getAttribute("aria-label"));
  });

  it("shows no count when nothing is wrong", async () => {
    await withReport(0);
    setup();
    const entry = screen.getByRole("button", { name: t("route.tagHealth") });
    expect(entry.querySelector(".nav-count")).toBeNull();
  });

  it("lists the entry in Local's flyout in the rail, with its count", async () => {
    await withReport(2);
    setup(true);
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    const entry = screen.getByRole("menuitem", { name: t("nav.tagHealthCount", { label: t("route.tagHealth"), count: 2 }) });
    expect(entry.querySelector(".nav-count")?.textContent).toBe("2");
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
