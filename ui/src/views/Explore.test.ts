// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { SearchHits, SearchResults, SourceInfo } from "../lib/api";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav, Route } from "../lib/nav.svelte";
import type { PlaylistActions } from "../lib/playlists.svelte";
import { sources } from "../lib/sources.svelte";
import { searchScope } from "../lib/searchScope.svelte";
import { lastSearch } from "../lib/lastSearch";
import { searchHistory } from "../lib/searchHistory.svelte";
import { fakePlayer } from "../lib/test/fakes";
import type { Toasts } from "../lib/toasts.svelte";
import { clearViewCache } from "../lib/viewCache";

const apiMock = vi.hoisted(() => ({
  search: vi.fn(),
  searchType: vi.fn(),
  searchSource: vi.fn(),
  getExplore: vi.fn(),
  getHistoryPage: vi.fn(),
  playTracks: vi.fn(),
  setSearchScope: vi.fn(),
}));

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, ...apiMock } };
});

import Explore from "./Explore.svelte";

beforeAll(() => {
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => void store.set(k, v),
    removeItem: (k: string) => void store.delete(k),
  });
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  globalThis.IntersectionObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
});

afterEach(cleanup);

const caps = { search: true, library: false, favorites: false, lyrics: false, artwork: false, tag_editing: false };
const source = (key: string, name: string, state: SourceInfo["state"]): SourceInfo => ({
  key,
  kind: key === "tidal" ? "tidal" : "local",
  name,
  state,
  activity: { kind: "none" },
  caps,
});

const tidalResults = {
  tracks: {
    items: [
      { id: 1, title: "Song 1", duration: 200, artists: [{ id: 1, name: "AC/DC" }], trackNumber: 1, volumeNumber: 1, explicit: false },
    ],
  },
  albums: { items: [] },
  artists: { items: [] },
  playlists: { items: [] },
} as unknown as SearchResults;

const localHits: SearchHits = {
  tracks: [{ track: "local:tr1", title: "Local Song", artist: "AC/DC", duration_secs: 200, available: true }],
  albums: [],
  artists: [],
  genres: [],
};

beforeEach(() => {
  clearViewCache();
  searchScope.reset();
  lastSearch.forget();
  apiMock.setSearchScope.mockReset().mockResolvedValue(undefined);
  apiMock.search.mockReset().mockResolvedValue(tidalResults);
  apiMock.searchSource.mockReset().mockResolvedValue(localHits);
  apiMock.getExplore.mockReset().mockResolvedValue([]);
  apiMock.getHistoryPage.mockReset().mockResolvedValue({ items: [] });
  sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "ready")]);
});

/// Mounts Explore on a history entry, optionally with a query in its route.
function mount(entry: number, route: Route = { name: "explore" }) {
  const nav = { route, entry, goto: vi.fn(), replace: vi.fn() } as unknown as Nav;
  render(Explore, {
    nav,
    player: fakePlayer(),
    favorites: { hasArtist: () => false, hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    playlistActions: { openPicker: vi.fn() } as unknown as PlaylistActions,
    toasts: { show: vi.fn() } as unknown as Toasts,
  });
  return nav;
}

async function typeSearch(text: string) {
  await fireEvent.input(screen.getByRole("combobox"), { target: { value: text } });
}

describe("Explore without TIDAL", () => {
  it("is the search alone with TIDAL signed out: TIDAL's rows are not asked for", async () => {
    sources.apply([source("tidal", "TIDAL", "signed_out"), source("local", "Local", "ready")]);
    mount(1);
    expect(screen.getByRole("combobox")).toBeTruthy();
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(apiMock.getExplore).not.toHaveBeenCalled();
    expect(apiMock.getHistoryPage).not.toHaveBeenCalled();
    expect(apiMock.search).not.toHaveBeenCalled();
  });

  it("loads TIDAL's rows once TIDAL can answer", async () => {
    sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "ready")]);
    mount(1);
    await waitFor(() => expect(apiMock.getExplore).toHaveBeenCalledOnce());
  });
});

/// The scope switch's button for `name`.
const scopeButton = (name: string) => screen.getByRole("button", { name });
const pressed = (name: string) => scopeButton(name).getAttribute("aria-pressed");

describe("Explore search scope", () => {
  it("shows the switch before anything is typed, on the scope picked last", () => {
    searchScope.load("local");
    mount(1);
    expect(pressed("Local")).toBe("true");
    expect(screen.getByRole("combobox").getAttribute("placeholder")).toBe("Search Local");
  });

  it("asks every source under All", async () => {
    mount(1);
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(screen.getByRole("region", { name: "TIDAL" })).toBeTruthy();
    expect(screen.getByText("Song 1")).toBeTruthy();
    expect(apiMock.searchSource).toHaveBeenCalledWith("local", "abc", 50);
  });

  it("never asks TIDAL under Local, and asks it once TIDAL is picked", async () => {
    mount(1);
    await fireEvent.click(scopeButton("Local"));
    expect(apiMock.setSearchScope).toHaveBeenCalledWith("local");
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(apiMock.search).not.toHaveBeenCalled();

    await fireEvent.click(scopeButton("TIDAL"));
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(apiMock.search).toHaveBeenCalledTimes(1);
  });

  it("never asks Local under TIDAL, and asks it once All is picked", async () => {
    mount(1);
    await fireEvent.click(scopeButton("TIDAL"));
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(apiMock.searchSource).not.toHaveBeenCalled();

    await fireEvent.click(scopeButton("All"));
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(apiMock.searchSource).toHaveBeenCalledTimes(1);
  });

  it("shows a failing source's message in its scope", async () => {
    apiMock.searchSource.mockReset().mockRejectedValue("The library is still opening.");
    mount(1);
    await fireEvent.click(scopeButton("Local"));
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText(/still opening/)).toBeTruthy());
  });

  it("asks nothing of a source that is not set up, and says so in its scope", async () => {
    sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "needs_setup")]);
    mount(1);
    await fireEvent.click(scopeButton("Local"));
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local is not set up yet.")).toBeTruthy());
    expect(apiMock.searchSource).not.toHaveBeenCalled();
  });

  it("writes the scope into the route, and Back to a route restores its scope", async () => {
    const nav = mount(1);
    await fireEvent.click(scopeButton("Local"));
    await typeSearch("abc");
    await waitFor(() => expect(nav.replace).toHaveBeenCalledWith({ name: "explore", q: "abc", scope: "local" }));
    cleanup();

    searchScope.load("tidal");
    mount(2, { name: "explore", q: "abc", scope: "local" });
    expect(pressed("Local")).toBe("true");
  });

  it("moves its scope with the scope keys while it is on screen", async () => {
    mount(1);
    expect(searchScope.canStep).toBe(true);
    searchScope.step(1);
    await waitFor(() => expect(pressed("TIDAL")).toBe("true"));
    searchScope.step(-1);
    searchScope.step(-1);
    await waitFor(() => expect(pressed("Local")).toBe("true"));
    cleanup();
    expect(searchScope.canStep).toBe(false);
  });

  it("shows the picked source's mark in the field, and the magnifier on All", async () => {
    mount(1);
    const glyph = () => document.querySelector(".search-icon path")?.getAttribute("d");
    const magnifier = glyph();
    await fireEvent.click(scopeButton("TIDAL"));
    await waitFor(() => expect(glyph()).not.toBe(magnifier));
    expect(document.querySelector(".search-bar")?.getAttribute("data-source-tone")).toBe("tidal");
    await fireEvent.click(scopeButton("All"));
    await waitFor(() => expect(glyph()).toBe(magnifier));
    expect(document.querySelector(".search-bar")?.hasAttribute("data-source-tone")).toBe(false);
  });

  it("lists the recent searches in the pocket beside the lip while the field has focus", async () => {
    const history = searchHistory();
    history.clear();
    history.record("Air");
    history.record("Bonobo");
    // A suggestion from listening history, beside the two recent searches.
    apiMock.getHistoryPage.mockResolvedValue({
      items: [{ track_id: "tidal:1", title: "T", artist: "Caribou", album: "A", duration_secs: 1, started_at: 0, listened_ms: 1, completed: true }],
    });
    mount(1);
    const field = screen.getByRole("combobox");
    await fireEvent.focus(field);
    const list = screen.getByRole("listbox", { name: "Recent searches" });
    expect(list.closest(".pocket")).toBeTruthy();
    expect(document.querySelector(".suggest")).toBeNull();
    expect(document.querySelector(".slab")?.classList.contains("open")).toBe(true);
    expect(screen.getAllByRole("option").map((o) => o.textContent?.trim())).toEqual(["Bonobo", "Air"]);
    const right = () => [...document.querySelectorAll(".side.end .link")].map((c) => c.textContent?.trim());
    await waitFor(() => expect(right()).toEqual(["Caribou"]));
    // The recent searches open with the history mark; the artists have none.
    expect(document.querySelector(".side.start .mark")).toBeTruthy();
    expect(document.querySelector(".side.end .mark")).toBeNull();

    // Typing keeps it open with every recent search, the ones that match first,
    // and the suggestions after the lip.
    const listed = () => screen.getAllByRole("option").map((o) => o.textContent?.trim());
    await fireEvent.input(field, { target: { value: "ai" } });
    expect(listed()).toEqual(["Air", "Bonobo"]);
    await fireEvent.input(field, { target: { value: "zz" } });
    expect(document.querySelector(".slab")?.classList.contains("open")).toBe(true);
    expect(listed()).toEqual(["Bonobo", "Air"]);
    expect(right()).toEqual(["Caribou"]);
    await fireEvent.input(field, { target: { value: "" } });

    await fireEvent.keyDown(field, { key: "ArrowDown" });
    await fireEvent.keyDown(field, { key: "ArrowDown" });
    expect(field.getAttribute("aria-activedescendant")).toBe("search-suggestion-1");
    expect(screen.getByRole("option", { name: "Air" }).getAttribute("aria-selected")).toBe("true");

    await fireEvent.click(screen.getByRole("option", { name: "Bonobo" }));
    await waitFor(() => expect(apiMock.searchSource).toHaveBeenCalledWith("local", "Bonobo", 50));
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(document.querySelector(".slab")?.classList.contains("open")).toBe(false);

    await fireEvent.blur(field);
    await fireEvent.focus(field);
    await fireEvent.input(field, { target: { value: "" } });
    await fireEvent.click(screen.getByRole("button", { name: "Clear recent searches" }));
    expect(history.entries).toEqual([]);
    expect(screen.queryByRole("listbox")).toBeNull();
    // The field still has focus, so the outline stays open (owner, 2026-12-19:
    // it shut and stayed shut), now round the artists alone.
    expect(document.querySelector(".slab")?.classList.contains("open")).toBe(true);
    expect(document.querySelector(".pocket")).toBeNull();
    const left = () => [...document.querySelectorAll(".side.start .link")].map((c) => c.textContent?.trim());
    await waitFor(() => expect(left()).toEqual(["Caribou"]));
  });

  it("opens round the artists while the field has focus with no recent search", async () => {
    searchHistory().clear();
    apiMock.getHistoryPage.mockResolvedValue({
      items: ["Caribou", "Daft Punk"].map((artist, i) => ({
        track_id: `tidal:${i + 1}`,
        title: "T",
        artist,
        album: "A",
        duration_secs: 1,
        started_at: 0,
        listened_ms: 1,
        completed: true,
      })),
    });
    mount(1);
    const words = (side: string) => [...document.querySelectorAll(`.side.${side} .link`)].map((c) => c.textContent?.trim());
    await waitFor(() => expect(words("end")).toEqual(["Daft Punk"]));
    expect(words("start")).toEqual(["Caribou"]);
    // The artists split between the recesses, with no mark on either side.
    expect(document.querySelector(".tray .mark")).toBeNull();
    const slab = () => document.querySelector(".slab");
    expect(slab()?.classList.contains("open")).toBe(false);

    const field = screen.getByRole("combobox");
    await fireEvent.focus(field);
    expect(slab()?.classList.contains("open")).toBe(true);
    // Nothing to list or clear: no listbox, no clear-all, and the words before the
    // lip stay where they rest.
    expect(slab()?.classList.contains("listing")).toBe(false);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "Clear recent searches" })).toBeNull();
    expect(field.getAttribute("aria-expanded")).toBe("false");
    expect(words("start")).toEqual(["Caribou"]);

    // Typing keeps it open with both sides; Esc and leaving the field close it.
    await fireEvent.input(field, { target: { value: "ca" } });
    expect(slab()?.classList.contains("open")).toBe(true);
    expect(words("start")).toEqual(["Caribou"]);
    expect(words("end")).toEqual(["Daft Punk"]);
    await fireEvent.keyDown(field, { key: "Escape" });
    expect(slab()?.classList.contains("open")).toBe(false);
    await fireEvent.click(field);
    expect(slab()?.classList.contains("open")).toBe(true);
    await fireEvent.blur(field);
    expect(slab()?.classList.contains("open")).toBe(false);
  });

  it("has no switch while only one source searches, and searches that source alone", async () => {
    sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "disabled")]);
    mount(1);
    expect(screen.queryByRole("button", { name: "All" })).toBeNull();
    expect(screen.getByRole("combobox").getAttribute("placeholder")).toBe("Search TIDAL");
  });

  it("marks only the recent searches among the chips under a field without a switch", async () => {
    sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "disabled")]);
    const history = searchHistory();
    history.clear();
    history.record("Air");
    apiMock.getHistoryPage.mockResolvedValue({
      items: [{ track_id: "tidal:1", title: "T", artist: "Caribou", album: "A", duration_secs: 1, started_at: 0, listened_ms: 1, completed: true }],
    });
    mount(1);
    const chip = (name: string) => screen.getByRole("button", { name: new RegExp(name) });
    await waitFor(() => expect(chip("Caribou")).toBeTruthy());
    expect(chip("Air").querySelector("svg")).toBeTruthy();
    expect(chip("Caribou").querySelector("svg")).toBeNull();
    history.clear();
  });
});

describe("Explore's last search", () => {
  it("comes back when Explore opens with no query, and is forgotten once the field is emptied", async () => {
    const first = mount(1);
    await fireEvent.click(scopeButton("Local"));
    await typeSearch("abc");
    await waitFor(() => expect(first.replace).toHaveBeenCalledWith({ name: "explore", q: "abc", scope: "local" }));
    cleanup();

    // The sidebar's Explore: the search, its scope and its results are back, and
    // the route takes its query again.
    const second = mount(2);
    expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("abc");
    expect(pressed("Local")).toBe("true");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    await waitFor(() => expect(second.replace).toHaveBeenCalledWith({ name: "explore", q: "abc", scope: "local" }));

    await fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("");
    await waitFor(() => expect(second.replace).toHaveBeenCalledWith({ name: "explore" }));
    cleanup();

    mount(3);
    expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("");
  });

  it("is the search a route with a query opened last", async () => {
    mount(1, { name: "explore", q: "older", scope: "all" });
    cleanup();
    mount(2);
    expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("older");
  });
});
