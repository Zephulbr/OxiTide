// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import KeyBar from "./components/KeyBar.svelte";
import { FRAME_KEY, REMOTE_KEY } from "./context";
import type { Tile } from "./convert";
import { choose, fakeRemote, keepsThings, LOCAL, mount, onLibrary, TIDAL } from "./pageFixture";
import Album from "./pages/Album.svelte";
import Artist from "./pages/Artist.svelte";
import Library from "./pages/Library.svelte";
import { noStandIns, standInForLayout, stroke } from "./playerFixture";
import { TileList } from "./tileList.svelte";

/// The keys of a page at the bottom, beside the cover that stays.

const track = (id: number) => ({
  id,
  title: `Song ${id}`,
  duration: 200,
  explicit: false,
  artists: [{ id: 9, name: "Band" }],
  album: { id: 5, title: "Loud", cover: null },
});
const albumOf = (tracks: number) => ({
  getAlbum: async () => ({ id: 5, title: "Loud", artists: [{ id: 9, name: "Band" }], cover: null, numberOfTracks: tracks, duration: 200 }),
  getAlbumTracks: async () => Array.from({ length: tracks }, (_, i) => track(i + 1)),
});

const bar = (name = "Loud") => screen.getByRole("group", { name });
const names = (group = bar()) => within(group).getAllByRole("button").map((key) => key.getAttribute("aria-label"));
const rows = () => document.querySelectorAll("[data-song]").length;

beforeEach(() => {
  standInForLayout();
  keepsThings();
});

afterEach(() => {
  cleanup();
  noStandIns();
});

describe("a page's keys", () => {
  it("are the menu, Play, Shuffle and the search, from the left", async () => {
    const playPageItems = vi.fn(async () => {});
    mount(Album, { ...albumOf(24), playPageItems }, { id: 5 });
    await screen.findByText("Song 1");
    expect(names()).toEqual(["More for Loud", "Play", "Shuffle", "Filter tracks"]);
    // None of them is in the page a second time.
    expect(screen.getAllByRole("button", { name: "Shuffle" })).toHaveLength(1);
    await fireEvent.click(screen.getByRole("button", { name: "Shuffle" }));
    await waitFor(() => expect(playPageItems).toHaveBeenCalledTimes(1));
    expect((playPageItems.mock.calls[0] as unknown[])[2]).toBe(true);
  });

  it("have no search for a short list, and the heart in the menu too", async () => {
    const setFavoriteAlbum = vi.fn(async () => {});
    const { fake } = mount(Album, { ...albumOf(3), setFavoriteAlbum }, { id: 5 });
    await screen.findByText("Song 1");
    expect(names()).toEqual(["More for Loud", "Play", "Shuffle"]);
    await fireEvent.click(screen.getByRole("button", { name: "More for Loud" }));
    await choose(fake, "Add to favorites");
    expect(setFavoriteAlbum).toHaveBeenCalledWith(5, true);
  });

  it("have an artist's radio in Shuffle's place", async () => {
    const list = { items: [track(1)], total: 1, limit: 10, offset: 0 };
    mount(Artist, { getArtist: async () => ({ id: 9, name: "Band" }), getArtistTopTracksPage: async () => list, getArtistAlbumsAll: async () => [], getSimilarArtists: async () => [] }, { id: 9 });
    await screen.findByText("Song 1");
    expect(names(bar("Band"))).toEqual(["More for Band", "Play", "Radio"]);
  });
});

describe("the search among them", () => {
  const box = () => screen.queryByRole<HTMLInputElement>("searchbox");
  const open = async () => {
    mount(Album, albumOf(24), { id: 5 });
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByRole("button", { name: "Filter tracks" }));
  };

  it("opens into a box with the keyboard, beside the others", async () => {
    await open();
    expect(document.activeElement).toBe(box());
    expect(names()).toEqual(["More for Loud", "Play", "Shuffle", "Clear filter"]);
    await fireEvent.input(box()!, { target: { value: "song 2" } });
    // 2, 20 to 24.
    expect(rows()).toBe(6);
  });

  it("stays open for as long as it leaves something out, and × ends it", async () => {
    await open();
    await fireEvent.input(box()!, { target: { value: "song 2" } });
    box()!.blur();
    await waitFor(() => expect(box()?.value).toBe("song 2"));
    await fireEvent.click(screen.getByRole("button", { name: "Clear filter" }));
    expect([box(), rows()]).toEqual([null, 24]);
  });

  it("goes when the keyboard goes and nothing was typed, or with Escape", async () => {
    await open();
    box()!.blur();
    await waitFor(() => expect(box()).toBeNull());
    await fireEvent.click(screen.getByRole("button", { name: "Filter tracks" }));
    await fireEvent.input(box()!, { target: { value: "song 2" } });
    await fireEvent.keyDown(box()!, { key: "Escape" });
    expect([box(), rows()]).toEqual([null, 24]);
  });

  it("puts the tabs away while the keyboard is up", async () => {
    const remote = fakeRemote();
    const frame = onLibrary();
    const tiles = Array.from({ length: 30 }, (_, i) => ({ key: `${i}`, title: `Tile ${i}`, subtitle: "", image: "" }) as unknown as Tile);
    remote.keys.page({ title: "Mixes", find: new TileList(() => tiles, () => "Filter mixes") });
    render(KeyBar, { context: new Map<unknown, unknown>([[REMOTE_KEY, remote], [FRAME_KEY, frame]]) });
    await fireEvent.click(screen.getByRole("button", { name: "Filter mixes" }));
    expect([frame.shell.typing, frame.shell.away.at]).toEqual([true, 1]);
    box()!.blur();
    expect([frame.shell.typing, frame.shell.away.at]).toEqual([false, 0]);
  });
});

describe("the Library's keys", () => {
  const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");
  const albums = { libraryAlbums: async () => ({ items: [], total: 0 }) };

  it("change the source, by a tap or a swipe along them", async () => {
    mount(Library, albums, {}, [TIDAL, LOCAL]);
    expect(names(bar("Library"))).toEqual([null, null, "Sort by"]);
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    expect(pressed("Local")).toBe("true");
    stroke(".keys .bar", [[260, 20], [240, 20], [200, 20], [170, 20]]);
    await waitFor(() => expect(pressed("TIDAL")).toBe("true"));
    // A short one changes nothing.
    stroke(".keys .bar", [[200, 20], [212, 20], [222, 20], [222, 20], [222, 20], [222, 20]]);
    expect(pressed("TIDAL")).toBe("true");
  });

  it("make way for those of a page that opens over it, and are there again after", async () => {
    const { fake } = mount(Library, albums, {}, [TIDAL, LOCAL]);
    const close = fake.keys.page({ title: "Tracks", menu: [{ label: "Play next", icon: "skip-forward", run: () => {} }] });
    await waitFor(() => expect(names(bar("Tracks"))).toEqual(["More for Tracks"]));
    close();
    await waitFor(() => expect(bar("Library")).toBeTruthy());
  });
});
