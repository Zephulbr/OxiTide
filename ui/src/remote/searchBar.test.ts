// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SourceInfo } from "../lib/api";
import SearchBar from "./components/SearchBar.svelte";
import Explore from "./pages/Explore.svelte";
import { fakeRemote, keepsThings, LOCAL, onExplore, TIDAL, type FakeApi } from "./pageFixture";
import { noStandIns, standInForLayout, stroke } from "./playerFixture";

/// Explore and the search bar over the small player, as they are together on the phone.

const none = { items: [], total: 0, limit: 20, offset: 0 };
const found = (title: string) => ({
  tracks: { ...none, items: [{ id: 4, title, duration: 200, explicit: false, artists: [{ id: 9, name: "Artist" }], album: null }] },
  albums: none,
  artists: none,
  playlists: none,
});
const nothing = { tracks: none, albums: none, artists: none, playlists: none };

function open(api: FakeApi = {}, list: SourceInfo[] = [TIDAL, LOCAL]) {
  const fake = fakeRemote(
    {
      getExplore: async () => [],
      search: async () => found("From TIDAL"),
      searchLocal: async () => ({ tracks: [], albums: [], artists: [{ artist: "local:a", name: "From the files" }] }),
      libraryAlbums: async () => none,
      libraryArtists: async () => none,
      localMixes: async () => [],
      localSoundMixes: async () => ({ shelves: [], analysed: 0, needed: 0 }),
      ...api,
    },
    list,
  );
  const frame = onExplore(fake);
  render(Explore, { context: frame.context });
  render(SearchBar, { context: frame.context });
  return { ...fake, ...frame };
}

const box = () => screen.getByRole<HTMLInputElement>("searchbox");
const type = (text: string) => fireEvent.input(box(), { target: { value: text } });
const row = (title: string) => screen.findByRole("button", { name: `Play ${title} by Artist` });
const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");

beforeEach(() => {
  standInForLayout();
  keepsThings();
});

afterEach(() => {
  cleanup();
  noStandIns();
  sessionStorage.clear();
});

describe("Explore's search bar", () => {
  it("does not bring the keyboard up by itself, and says which source it searches", async () => {
    open();
    expect(document.activeElement).toBe(document.body);
    expect(box().placeholder).toBe("Search TIDAL");
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    expect(box().placeholder).toBe("Search your files");
  });

  it("puts the tabs away while the keyboard is up", () => {
    const { shell } = open();
    box().focus();
    expect([shell.typing, shell.away.at]).toEqual([true, 1]);
    box().blur();
    expect([shell.typing, shell.away.at]).toEqual([false, 0]);
  });

  it("shows the last searches over the empty box, runs one again and forgets one", async () => {
    const asked = vi.fn(async () => found("From TIDAL"));
    open({ search: asked });
    box().focus();
    await type("veil");
    await row("From TIDAL");
    await fireEvent.submit(screen.getByRole("search"));
    // The keyboard is gone, so the results have the screen.
    expect(document.activeElement).not.toBe(box());
    await fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(document.activeElement).toBe(box());
    await fireEvent.click(await screen.findByRole("button", { name: "veil" }));
    expect([box().value, screen.queryByText("Recent searches")]).toEqual(["veil", null]);
    await type("");
    box().focus();
    await fireEvent.click(await screen.findByRole("button", { name: "Remove “veil” from recent searches" }));
    expect(screen.queryByText("Recent searches")).toBeNull();
  });

  it("changes the source with a swipe along it, either way", async () => {
    const { search } = open();
    await type("low orbit");
    await row("From TIDAL");
    stroke(".search .bar", [[260, 20], [240, 20], [200, 20], [170, 20]]);
    await waitFor(() => expect(pressed("Local")).toBe("true"));
    expect(search.way).toBe(1);
    expect(await screen.findAllByText("From the files")).not.toHaveLength(0);
    stroke(".search .bar", [[260, 20], [240, 20], [200, 20], [170, 20]]);
    await waitFor(() => expect(pressed("TIDAL")).toBe("true"));
    // A short one goes back to where it was.
    stroke(".search .bar", [[200, 20], [212, 20], [222, 20], [222, 20], [222, 20], [222, 20]]);
    expect(pressed("TIDAL")).toBe("true");
  });

  it("has no sources to change when there is only one", () => {
    const { search } = open({}, [TIDAL]);
    expect(screen.queryByRole("group", { name: "Source" })).toBeNull();
    stroke(".search .bar", [[260, 20], [240, 20], [200, 20], [170, 20]]);
    expect(search.source).toBe("tidal");
  });

  it("offers the other source when this one has nothing", async () => {
    open({ search: async () => nothing });
    await type("zzz");
    await fireEvent.click(await screen.findByRole("button", { name: "Look in your files" }));
    expect(await screen.findAllByText("From the files")).not.toHaveLength(0);
    expect(pressed("Local")).toBe("true");
  });

  it("drops a reply that lands after the box was cleared", async () => {
    let reply: (value: unknown) => void = () => {};
    const asked = vi.fn(() => new Promise((resolve) => (reply = resolve)));
    open({ search: asked });
    await type("veil");
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(1), { timeout: 2000 });
    await type("");
    reply(found("Liar Veil"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByText("Liar Veil")).toBeNull();
    expect(screen.queryByText(/Searching/)).toBeNull();
  });
});

describe("what a search found", () => {
  const tracks = Array.from({ length: 9 }, (_, i) => ({ ...found(`Song ${i}`).tracks.items[0], id: i + 1 }));
  const artist = { id: 7, name: "Low Orbit", picture: null };
  const all = { ...nothing, tracks: { ...none, items: tracks }, artists: { ...none, items: [artist] } };

  it("has the best match on top, a few songs and the rest behind a key", async () => {
    const topTracks = vi.fn(async () => ({ items: [tracks[3]], total: 1, limit: 10, offset: 0 }));
    const playPageItems = vi.fn(async () => {});
    open({ search: async () => all, getArtistTopTracksPage: topTracks, playPageItems });
    await type("low orbit");
    await row("Song 0");
    const rows = () => document.querySelectorAll("[data-song]").length;
    expect(rows()).toBe(4);
    await fireEvent.click(screen.getByRole("button", { name: "Play Low Orbit" }));
    await waitFor(() => expect(playPageItems).toHaveBeenCalledTimes(1));
    expect(topTracks).toHaveBeenCalledWith(7, 0, 10);
    await fireEvent.click(screen.getByRole("button", { name: "See all tracks" }));
    expect(rows()).toBe(9);
    expect(screen.queryByText("Top result")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Artists" }));
    expect([rows(), screen.getByRole("link", { name: /Low Orbit/ }).getAttribute("href")]).toEqual([0, "#/artist/7"]);
  });

  it("plays a tapped song with the others found, and keeps the search", async () => {
    const playPageItems = vi.fn(async () => {});
    const { search } = open({ search: async () => all, playPageItems });
    await type("low orbit");
    await fireEvent.click(await row("Song 2"));
    await waitFor(() => expect(playPageItems).toHaveBeenCalledTimes(1));
    const [items, start] = playPageItems.mock.calls[0] as unknown as [{ id: number }[], number];
    expect([items.length, start]).toEqual([9, 2]);
    expect(search.recent).toEqual(["low orbit"]);
  });
});
