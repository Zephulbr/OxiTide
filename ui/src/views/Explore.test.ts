// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { SearchHits, SearchResults, SourceInfo } from "../lib/api";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav, Route } from "../lib/nav.svelte";
import type { PlaylistActions } from "../lib/playlists.svelte";
import { sources } from "../lib/sources.svelte";
import { resetTabMemory } from "../lib/searchTabs";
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
};

beforeEach(() => {
  clearViewCache();
  resetTabMemory();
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

describe("Explore search tabs", () => {
  it("answers Top from every source, and opening a tab asks nothing again", async () => {
    mount(1);
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(screen.getByRole("region", { name: "TIDAL" })).toBeTruthy();
    expect(screen.getByText("Song 1")).toBeTruthy();

    await fireEvent.click(screen.getByRole("tab", { name: "Local" }));
    expect(screen.getByRole("tab", { name: "Local" }).getAttribute("aria-selected")).toBe("true");
    expect(apiMock.search).toHaveBeenCalledTimes(1);
    expect(apiMock.searchSource).toHaveBeenCalledTimes(1);
    expect(apiMock.searchSource).toHaveBeenCalledWith("local", "abc", 50);
  });

  it("shows a failing source's message in its tab while TIDAL's results stay", async () => {
    apiMock.searchSource.mockReset().mockRejectedValue("The library is still opening.");
    mount(1);
    await typeSearch("abc");
    await waitFor(() => expect(apiMock.searchSource).toHaveBeenCalled());
    await fireEvent.click(screen.getByRole("tab", { name: "Local" }));
    await waitFor(() => expect(screen.getByText(/still opening/)).toBeTruthy());
    await fireEvent.click(screen.getByRole("tab", { name: "TIDAL" }));
    expect(screen.getByText("Song 1")).toBeTruthy();
  });

  it("asks nothing of a source that is not set up, and says so in its tab", async () => {
    sources.apply([source("tidal", "TIDAL", "ready"), source("local", "Local", "needs_setup")]);
    mount(1);
    await typeSearch("abc");
    await waitFor(() => expect(apiMock.search).toHaveBeenCalled());
    await fireEvent.click(screen.getByRole("tab", { name: "Local" }));
    expect(screen.getByText("Local is not set up yet.")).toBeTruthy();
    expect(apiMock.searchSource).not.toHaveBeenCalled();
  });

  it("Back returns to the tab each history entry showed, and asks nothing again", async () => {
    mount(1);
    await typeSearch("abc");
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    await fireEvent.click(screen.getByRole("tab", { name: "Local" }));
    cleanup();

    mount(2, { name: "explore", q: "abc" });
    expect(screen.getByRole("tab", { name: "Local" }).getAttribute("aria-selected")).toBe("true");
    await fireEvent.click(screen.getByRole("tab", { name: "TIDAL" }));
    cleanup();

    mount(1, { name: "explore", q: "abc" });
    expect(screen.getByRole("tab", { name: "Local" }).getAttribute("aria-selected")).toBe("true");
    expect(apiMock.search).toHaveBeenCalledTimes(1);
    expect(apiMock.searchSource).toHaveBeenCalledTimes(1);
  });
});
