// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { SourceInfo } from "../api";
import type { CollectionActions } from "../collectionActions.svelte";
import type { CollectionTree } from "../collection.svelte";
import { t } from "../i18n.svelte";
import { M3U8_CONTEXT, type M3u8Transfer } from "../m3u8Transfer.svelte";
import { menu } from "../menu.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { playSource } from "../playSource.svelte";
import { sources } from "../sources.svelte";
import Sidebar from "./Sidebar.svelte";

vi.mock("../api", () => ({ api: { setPlaySource: vi.fn(async () => {}) } }));
vi.mock("../viewData", () => ({ prefetchIntent: () => ({}) }));
vi.mock("../edgeFade", () => ({ edgeFade: () => ({}) }));
vi.mock("../playlistView.svelte", () => ({
  playlistView: () => ({ prefs: { sort: "alpha", dir: "asc", filter: "all" } }),
}));

const own = vi.hoisted(() => ({ list: [] as { id: string; name: string; count: number; covers: string[] }[], loaded: true }));
vi.mock("../oxitidePlaylists.svelte", () => ({ oxitidePlaylists: own }));
const binned = vi.hoisted(() => ({ list: [] as { id: string }[] }));
vi.mock("../deletedPlaylists.svelte", () => ({ deletedPlaylists: binned }));

const A = "oxitide:11111111-1111-4111-8111-111111111111";
const B = "oxitide:22222222-2222-4222-8222-222222222222";

function source(key: "tidal" | "local", state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key,
    name: key === "tidal" ? "TIDAL" : "Local",
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

function setup(route: Record<string, unknown> = { name: "home" }, rail = false, transfer?: M3u8Transfer) {
  const nav = { route, goto: vi.fn(), canBack: false, canForward: false } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
  };
  const playlistActions = { openCreateOxitide: vi.fn() } as unknown as PlaylistActions & {
    openCreateOxitide: ReturnType<typeof vi.fn>;
  };
  render(Sidebar, {
    props: {
      nav,
      rail,
      onToggleRail: () => {},
      collection: { root: [], error: null } as unknown as CollectionTree,
      playlistActions,
      actions: {} as CollectionActions,
    },
    context: new Map(transfer ? [[M3U8_CONTEXT, transfer]] : []),
  });
  return { nav, playlistActions };
}

/// The app's transfer, as far as the sidebar reads it.
function fakeTransfer(busy = false) {
  return { busy, importPlaylist: vi.fn(async () => {}) } as unknown as M3u8Transfer & {
    importPlaylist: ReturnType<typeof vi.fn>;
  };
}

afterEach(() => {
  cleanup();
  menu.close(false);
  own.list = [];
  binned.list = [];
  playSource.set(null);
  sources.apply([]);
});

describe("the sidebar's OxiTide playlists section", () => {
  it("lists each playlist with its name and count, under its own heading", () => {
    own.list = [
      { id: A, name: "Road trip", count: 12, covers: [] },
      { id: B, name: "Focus", count: 0, covers: [] },
    ];
    setup();
    expect(screen.getByText(t("nav.oxitidePlaylists"))).toBeTruthy();
    const group = screen.getByRole("group", { name: t("nav.oxitidePlaylists") });
    const rows = group.querySelectorAll("button");
    expect([...rows].map((row) => row.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      `Road trip ${t("common.trackCount", { count: 12 })}`,
      `Focus ${t("common.trackCount", { count: 0 })}`,
    ]);
  });

  it("shows each playlist's covers: a mosaic of four, one cover whole, or the blank tile", () => {
    const art = (n: number) => `tidal:00000000-0000-4000-8000-00000000000${n}`;
    own.list = [
      { id: A, name: "Road trip", count: 6, covers: [art(1), art(2), art(3), art(4)] },
      { id: B, name: "Focus", count: 2, covers: [art(5)] },
      { id: "oxitide:33333333-3333-4333-8333-333333333333", name: "Empty", count: 0, covers: [] },
    ];
    setup();
    const row = (name: string) => screen.getByRole("button", { name: new RegExp(name) });
    expect(row("Road trip").querySelectorAll(".mosaic img")).toHaveLength(4);
    expect(row("Focus").querySelector(".mosaic")).toBeNull();
    expect(row("Focus").querySelectorAll("img")).toHaveLength(1);
    expect(row("Empty").querySelector("img")).toBeNull();
  });

  it("sits above the sources, while TIDAL's own playlists stay in TIDAL's section", () => {
    sources.apply([source("tidal", "ready"), source("local", "ready")]);
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    setup();
    const ownHead = screen.getByText(t("nav.oxitidePlaylists"));
    const tidal = screen.getByRole("button", { name: "TIDAL" });
    const local = screen.getByRole("button", { name: "Local" });
    expect(ownHead.compareDocumentPosition(tidal) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(ownHead.compareDocumentPosition(local) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // TIDAL's tree is headed "Playlists" (TIDAL also has a page of that name), under TIDAL.
    const heads = [...document.querySelectorAll<HTMLElement>(".playlist-title")];
    expect(heads.map((head) => head.textContent)).toEqual([t("nav.oxitidePlaylists"), t("route.playlists")]);
    expect(document.getElementById("source-pages-tidal")?.contains(heads[1])).toBe(true);
  });

  it("stays when TIDAL is off, since it depends on no source", () => {
    sources.apply([source("tidal", "disabled"), source("local", "ready")]);
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    setup();
    expect(screen.getByText("Road trip")).toBeTruthy();
    expect(screen.queryByText(t("route.playlists"))).toBeNull();
  });

  it("says there are none yet, and offers a new one that opens the create step", async () => {
    const { playlistActions } = setup();
    expect(screen.getByText(t("nav.oxitideEmpty"))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("picker.newPlaylist") }));
    expect(playlistActions.openCreateOxitide).toHaveBeenCalledTimes(1);
  });

  it("leads to Recently deleted only while something is in it", async () => {
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    setup();
    expect(screen.queryByText("Recently deleted")).toBeNull();
    cleanup();
    binned.list = [{ id: B }];
    const { nav } = setup();
    const row = screen.getByRole("button", { name: /Recently deleted/ });
    expect(row.textContent?.replace(/\s+/g, " ").trim()).toBe("Recently deleted 1");
    await fireEvent.click(row);
    expect(nav.goto).toHaveBeenCalledWith({ name: "deleted-playlists" });
  });

  it("has Recently deleted at the end of the collapsed rail's menu too", async () => {
    binned.list = [{ id: B }];
    setup({ name: "deleted-playlists" }, true);
    const button = screen.getByRole("button", { name: t("nav.oxitidePlaylists") });
    expect(button.getAttribute("aria-current")).toBe("page");
    await fireEvent.click(button);
    expect(menu.open?.items.slice(-1)[0]).toMatchObject({ id: "deleted-playlists", selected: true });
  });

  it("opens a playlist with its full ref as the route's id", async () => {
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    const { nav } = setup();
    await fireEvent.click(screen.getByRole("button", { name: /Road trip/ }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "playlist", id: A });
  });

  it("highlights the playlist that is open, and not a TIDAL playlist with the same shape of route", () => {
    own.list = [
      { id: A, name: "Road trip", count: 1, covers: [] },
      { id: B, name: "Focus", count: 1, covers: [] },
    ];
    setup({ name: "playlist", id: B });
    expect(screen.getByRole("button", { name: /Focus/ }).getAttribute("aria-current")).toBe("page");
    expect(screen.getByRole("button", { name: /Road trip/ }).getAttribute("aria-current")).toBeNull();
  });

  it("marks the playlist that is playing", () => {
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    playSource.set({ kind: "playlist", name: "Road trip", route: { name: "playlist", id: A } }, ["tidal:1"]);
    setup();
    expect(screen.getByRole("button", { name: /Road trip/ }).classList.contains("source")).toBe(true);
  });

  it("is one icon on the rail, and the icon lists the playlists in a menu", async () => {
    own.list = [
      { id: A, name: "Road trip", count: 1, covers: [] },
      { id: B, name: "Focus", count: 1, covers: [] },
    ];
    const { nav, playlistActions } = setup({ name: "home" }, true);
    expect(screen.queryByText("Road trip")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: t("nav.oxitidePlaylists") }));
    const items = menu.open?.items ?? [];
    expect(items.map((item) => item.label)).toEqual(["Road trip", "Focus", t("picker.newPlaylist")]);
    items[1].run();
    expect(nav.goto).toHaveBeenCalledWith({ name: "playlist", id: B });
    items[2].run();
    expect(playlistActions.openCreateOxitide).toHaveBeenCalled();
  });
});

describe("importing an M3U8 playlist from the sidebar", () => {
  it("has an import button in the section's head, beside the new-playlist one", async () => {
    const transfer = fakeTransfer();
    setup({ name: "home" }, false, transfer);
    const head = document.querySelector("#own-playlists-head")?.parentElement as HTMLElement;
    const buttons = [...head.querySelectorAll("button")].map((button) => button.getAttribute("aria-label"));
    expect(buttons).toEqual([t("picker.newPlaylist"), t("m3u8.import")]);

    await fireEvent.click(screen.getByRole("button", { name: t("m3u8.import") }));
    expect(transfer.importPlaylist).toHaveBeenCalledTimes(1);
  });

  it("is disabled while a transfer is running", () => {
    setup({ name: "home" }, false, fakeTransfer(true));
    expect((screen.getByRole("button", { name: t("m3u8.import") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("is in the rail's menu, after the new-playlist item", async () => {
    own.list = [{ id: A, name: "Road trip", count: 1, covers: [] }];
    const transfer = fakeTransfer();
    setup({ name: "home" }, true, transfer);
    await fireEvent.click(screen.getByRole("button", { name: t("nav.oxitidePlaylists") }));
    const items = menu.open?.items ?? [];
    expect(items.map((item) => item.label)).toEqual(["Road trip", t("picker.newPlaylist"), t("m3u8.import")]);
    items[2].run();
    expect(transfer.importPlaylist).toHaveBeenCalledTimes(1);
  });

  it("is not offered without a transfer (outside the app)", () => {
    setup();
    expect(screen.queryByRole("button", { name: t("m3u8.import") })).toBeNull();
  });
});
