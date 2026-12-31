// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/svelte";
import type { AlbumSummary, CollectionEntry, TrackSummary } from "../lib/api";
import LocalAlbum from "./pages/LocalAlbum.svelte";
import LocalArtist from "./pages/LocalArtist.svelte";
import Library from "./pages/Library.svelte";
import { choose, keepsThings, LOCAL, mount, source, TIDAL } from "./pageFixture";

/// The Library and the Local pages over a mocked RPC: no network, no PC. Each call the page makes goes to
/// one of these fakes, and the tests read what it asked for.
const HASH = "aabcdefghijklmnopqrstuvwxy2";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function album(n: number, patch: Partial<AlbumSummary> = {}): AlbumSummary {
  return {
    album: `local:rec${n}`,
    title: `Record ${n}`,
    artist: "Band",
    artists: [{ ref: "local:band1", name: "Band" }],
    year: 2000 + n,
    art: `local:${HASH}`,
    compilation: false,
    ...patch,
  };
}

function track(n: number, patch: Partial<TrackSummary> = {}): TrackSummary {
  return {
    track: `local:t${n}`,
    title: `Song ${n}`,
    artist: "Band",
    artists: [{ ref: "local:band1", name: "Band" }],
    album: "Record 1",
    album_ref: "local:rec1",
    duration_secs: 100 + n,
    art: `local:${HASH}`,
    available: true,
    ...patch,
  };
}

const links = () => screen.getAllByRole("link").map((link) => link.getAttribute("href"));
/// The three keys over the shelves.
const ways = () => links().slice(0, 3);
const shelf = () => links().slice(3);
const TIDAL_WAYS = ["#/favorites/tracks", "#/favorites/mixes", "#/history"];
const LOCAL_WAYS = ["#/local/tracks", "#/local/mixes", "#/history"];
const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");

describe("Library", () => {
  const albums = () => vi.fn(async () => ({ items: [album(1)], total: 1 }));

  it("has TIDAL's side and the files' side, and keeps the one that was chosen", async () => {
    keepsThings();
    mount(Library, { libraryAlbums: albums() }, {}, [TIDAL, LOCAL]);
    expect([pressed("TIDAL"), ways()]).toEqual(["true", TIDAL_WAYS]);
    expect(screen.getByRole("button", { name: "Playlists" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Local" }));
    expect([pressed("Local"), ways()]).toEqual(["true", LOCAL_WAYS]);
    // The PC's own playlists come later (RM2-D26).
    expect(screen.queryByRole("button", { name: "Playlists" })).toBeNull();
    await screen.findByText("Record 1");
    cleanup();
    mount(Library, { libraryAlbums: albums() }, {}, [TIDAL, LOCAL]);
    expect([pressed("Local"), ways()]).toEqual(["true", LOCAL_WAYS]);
  });

  it("is only the files' side while TIDAL is signed out", async () => {
    mount(Library, { libraryAlbums: albums() }, {}, [source("tidal", "signed_out"), LOCAL]);
    expect(await screen.findByText("Record 1")).toBeTruthy();
    expect(ways()).toEqual(LOCAL_WAYS);
    expect(screen.queryByRole("button", { name: "TIDAL" })).toBeNull();
  });

  it("is only TIDAL's side when the PC cannot say which sources are on, or Local has no folder", () => {
    for (const list of [null, [TIDAL, source("local", "needs_setup")]]) {
      mount(Library, {}, {}, list);
      expect(ways()).toEqual(TIDAL_WAYS);
      expect(screen.queryByRole("button", { name: "Local" })).toBeNull();
      cleanup();
    }
  });

  it("says how many there are behind a key once the PC has told", async () => {
    mount(Library, {
      getHistoryPage: async () => ({ items: [], total: 61, offset: 0, limit: 1 }),
      getFavoriteIds: async () => ({ tracks: [1, 2, 3], albums: [], artists: [], playlists: [] }),
    });
    expect(await screen.findByText("3 tracks")).toBeTruthy();
    expect(await screen.findByText("61 tracks")).toBeTruthy();
  });

  it("shows TIDAL's playlists with their folders, and sorts them itself", async () => {
    const entries = [
      { kind: "playlist", uuid: "p-1", title: "Zebra", numberOfTracks: 3 },
      { kind: "folder", id: "f-1", name: "Road trips", totalNumberOfItems: 2 },
      { kind: "playlist", uuid: "p-2", title: "Apple", numberOfTracks: 1 },
    ] as unknown as CollectionEntry[];
    const getCollectionItems = vi.fn(async () => entries);
    const { fake } = mount(Library, { getCollectionItems });
    await screen.findByText("Zebra");
    expect(shelf()).toEqual(["#/playlist/p-1", "#/playlists/f-1", "#/playlist/p-2"]);
    await fireEvent.click(screen.getByRole("button", { name: "Sort by" }));
    expect(fake.actions.sheet?.items.map((it) => [it.label, it.chosen])).toEqual([
      ["Recently added", true],
      ["Name A–Z", false],
    ]);
    await choose(fake, "Name A–Z");
    await waitFor(() => expect(shelf()).toEqual(["#/playlists/f-1", "#/playlist/p-2", "#/playlist/p-1"]));
    expect(getCollectionItems).toHaveBeenCalledTimes(1);
  });
});

describe("The Library's albums from the PC's files", () => {
  it("are a grid of covers served by the PC's art route, in the order the PC is asked for", async () => {
    const libraryAlbums = vi.fn(async () => ({ items: [album(1), album(2)], total: 2 }));
    const { fake } = mount(Library, { libraryAlbums }, {}, [LOCAL]);
    expect(await screen.findByText("Record 1")).toBeTruthy();
    expect(screen.getByText("Record 2")).toBeTruthy();
    const page = { offset: 0, limit: 60 };
    expect(libraryAlbums).toHaveBeenCalledWith({ sort: "recently_added", direction: "descending", page });
    expect(shelf()).toEqual(["#/local/album/rec1", "#/local/album/rec2"]);
    const covers = [...document.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    expect(covers.length).toBeGreaterThan(0);
    for (const src of covers) expect(src).toBe(`/api/art/${HASH}?s=320`);
    await fireEvent.click(screen.getByRole("button", { name: "Sort by" }));
    await choose(fake, "Artist A–Z");
    await waitFor(() => expect(libraryAlbums).toHaveBeenLastCalledWith({ sort: "artist", direction: "ascending", page }));
  });

  it("say so when there are none", async () => {
    mount(Library, { libraryAlbums: vi.fn(async () => ({ items: [], total: 0 })) }, {}, [LOCAL]);
    expect(await screen.findByText("Nothing here yet.")).toBeTruthy();
  });

  it("show the failure and are asked for again", async () => {
    const libraryAlbums = vi
      .fn()
      .mockRejectedValueOnce(new Error("unavailable: the local library is still opening"))
      .mockResolvedValue({ items: [album(1)], total: 1 });
    mount(Library, { libraryAlbums }, {}, [LOCAL]);
    expect(await screen.findByText(/still opening/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /retry/i }));
    expect(await screen.findByText("Record 1")).toBeTruthy();
  });
});

describe("The Library's artists from the PC's files", () => {
  it("are round tiles that open their pages", async () => {
    const libraryArtists = vi.fn(async () => ({
      items: [{ artist: "local:band1", name: "Band" }],
      total: 1,
    }));
    mount(Library, { libraryAlbums: async () => ({ items: [], total: 0 }), libraryArtists }, {}, [LOCAL]);
    await fireEvent.click(screen.getByRole("button", { name: "Artists" }));
    expect(await screen.findByText("Band")).toBeTruthy();
    expect(libraryArtists).toHaveBeenCalledWith({
      include_track_artists: false,
      sort: "recently_added",
      page: { offset: 0, limit: 60 },
    });
    expect(shelf()).toEqual(["#/local/artist/band1"]);
  });
});

describe("A Local album", () => {
  const detail = {
    album: album(1, { track_count: 3 }),
    tracks: [track(1), track(2, { available: false }), track(3)],
  };

  it("shows its tracks in order, links its artist, and marks a track whose drive is away", async () => {
    const libraryAlbum = vi.fn(async () => detail);
    mount(LocalAlbum, { libraryAlbum }, { id: "rec1" });
    expect(await screen.findByText("Song 1")).toBeTruthy();
    expect(libraryAlbum).toHaveBeenCalledWith("local:rec1");
    expect(screen.getByText("Song 3")).toBeTruthy();
    expect(screen.getByText(/Unavailable/)).toBeTruthy();
    expect(screen.getByRole("link", { name: "Band" }).getAttribute("href")).toBe("#/local/artist/band1");
    expect(screen.getByText(/3 tracks/)).toBeTruthy();
  });

  it("plays from a row and from Play, by ref, without the unavailable track", async () => {
    const playTracks = vi.fn(async () => {});
    mount(LocalAlbum, { libraryAlbum: vi.fn(async () => detail), playTracks }, { id: "rec1" });
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByRole("button", { name: /Play Song 3/ }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledTimes(1));
    const [items, start, shuffle] = playTracks.mock.calls[0] as unknown as [{ track_id: string }[], number, boolean];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start).toBe(1);
    expect(shuffle).toBe(false);

    // A row play holds the head's keys until it is sent (`SongList.preparing`).
    const play = screen.getByRole("button", { name: /^Play$/ }) as HTMLButtonElement;
    await waitFor(() => expect(play.disabled).toBe(false));
    await fireEvent.click(play);
    await waitFor(() => expect(playTracks).toHaveBeenCalledTimes(2));
    expect((playTracks.mock.calls[1] as unknown as [unknown, number])[1]).toBe(0);
  });

  it("adds the whole album to the queue from its menu, leaving out what cannot play", async () => {
    const queueAdd = vi.fn(async () => {});
    const { fake } = mount(LocalAlbum, { libraryAlbum: vi.fn(async () => detail), queueAdd }, { id: "rec1" });
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByRole("button", { name: "More for Record 1" }));
    await choose(fake, "Add all to queue");
    await waitFor(() => expect(queueAdd).toHaveBeenCalledTimes(1));
    const [items] = queueAdd.mock.calls[0] as unknown as [{ track_id: string }[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
  });
});

describe("A Local artist", () => {
  const libraryArtist = () =>
    vi.fn(async () => ({
      artist: { artist: "local:band1", name: "Band", art: `local:${HASH}` },
      albums: [album(1), album(2)],
    }));

  it("shows its albums and nothing from TIDAL", async () => {
    const asked = libraryArtist();
    mount(LocalArtist, { libraryArtist: asked }, { id: "band1" });
    expect(await screen.findByText("Record 2")).toBeTruthy();
    expect(asked).toHaveBeenCalledWith("local:band1");
    expect(links()).toEqual(["#/local/album/rec1", "#/local/album/rec2"]);
  });

  /// A Local artist's own cover stands in for a picture; the hero asks for it at the
  /// artist size, one of the PC's cover steps (`local_art::SIZES`).
  it("asks for its picture at the artist size", async () => {
    mount(LocalArtist, { libraryArtist: libraryArtist() }, { id: "band1" });
    await screen.findByText("Record 1");
    const images = [...document.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    expect(images).toContain(`/api/art/${HASH}?s=750`);
  });

  it("plays everything of theirs, album by album", async () => {
    const libraryTracks = vi.fn(async () => ({ items: [track(1), track(2)], total: 2 }));
    const playTracks = vi.fn(async () => {});
    mount(LocalArtist, { libraryArtist: libraryArtist(), libraryTracks, playTracks }, { id: "band1" });
    await screen.findByText("Record 1");
    expect(libraryTracks).toHaveBeenCalledWith({
      sort: "album",
      direction: "ascending",
      artist: "local:band1",
      page: { offset: 0, limit: 100 },
    });
    await fireEvent.click(screen.getByRole("button", { name: /^Play$/ }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledTimes(1));
    const [items] = playTracks.mock.calls[0] as unknown as [{ track_id: string }[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t2"]);
  });

  it("still shows its albums when its tracks cannot be read", async () => {
    const libraryTracks = async () => Promise.reject(new Error("timeout: no answer"));
    mount(LocalArtist, { libraryArtist: libraryArtist(), libraryTracks }, { id: "band1" });
    expect(await screen.findByText("Record 1")).toBeTruthy();
    expect((screen.getByRole("button", { name: /^Play$/ }) as HTMLButtonElement).disabled).toBe(true);
  });
});
