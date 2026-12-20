// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { AlbumSummary, SourceInfo, TrackSummary } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import { REMOTE_KEY, type Remote } from "./context";
import LocalAlbum from "./pages/LocalAlbum.svelte";
import LocalAlbums from "./pages/LocalAlbums.svelte";
import LocalArtist from "./pages/LocalArtist.svelte";
import LocalArtists from "./pages/LocalArtists.svelte";
import Library from "./pages/Library.svelte";

/// The Local pages over a mocked RPC: no network, no PC. Each call the page makes goes to
/// one of these fakes, and the tests read what it asked for.
const HASH = "aabcdefghijklmnopqrstuvwxy2";

afterEach(cleanup);

function info(key: string, state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
  };
}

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

function remote(api: Partial<Record<keyof RemoteApi, unknown>>): Remote {
  const full = api as unknown as RemoteApi;
  return {
    api: full,
    store: { state: { current: null } } as never,
    actions: new RemoteActions(full),
  };
}

function mount(component: Parameters<typeof render>[0], api: Partial<Record<keyof RemoteApi, unknown>>, props = {}) {
  const fake = remote(api);
  return { fake, ...render(component, { props, context: new Map([[REMOTE_KEY, fake]]) }) };
}

describe("Library", () => {
  it("offers Local's pages first when Local is on, and TIDAL's while TIDAL is usable", async () => {
    mount(Library, { getSources: vi.fn(async () => [info("tidal", "ready"), info("local", "ready")]) });
    expect(await screen.findByText("Local albums")).toBeTruthy();
    expect(screen.getByText("Local artists")).toBeTruthy();
    expect(screen.getByText("Playlists")).toBeTruthy();
    const hrefs = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(hrefs.slice(0, 2)).toEqual(["#/local/albums", "#/local/artists"]);
  });

  it("hides TIDAL's pages while TIDAL is signed out and Local is on", async () => {
    mount(Library, { getSources: vi.fn(async () => [info("tidal", "signed_out"), info("local", "ready")]) });
    expect(await screen.findByText("Local albums")).toBeTruthy();
    expect(screen.queryByText("Playlists")).toBeNull();
    expect(screen.queryByText("Recently played")).toBeNull();
  });

  it("shows only TIDAL's pages when the PC cannot say which sources are on, or Local has no folder", async () => {
    const failing = mount(Library, { getSources: vi.fn(async () => Promise.reject(new Error("offline"))) });
    await waitFor(() => expect(failing.fake.api.getSources).toHaveBeenCalled());
    expect(screen.getByText("Playlists")).toBeTruthy();
    expect(screen.queryByText("Local albums")).toBeNull();
    cleanup();
    mount(Library, { getSources: vi.fn(async () => [info("tidal", "ready"), info("local", "needs_setup")]) });
    expect(await screen.findByText("Playlists")).toBeTruthy();
    expect(screen.queryByText("Local albums")).toBeNull();
  });
});

describe("Local albums", () => {
  it("lists albums as a grid of covers served by the PC's art route and asks for Local's library", async () => {
    const libraryAlbums = vi.fn(async () => ({ items: [album(1), album(2)], total: 2 }));
    mount(LocalAlbums, { libraryAlbums });
    expect(await screen.findByText("Record 1")).toBeTruthy();
    expect(screen.getByText("Record 2")).toBeTruthy();
    expect(libraryAlbums).toHaveBeenCalledWith({
      sort: "artist",
      direction: "ascending",
      page: { offset: 0, limit: 60 },
    });
    const links = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(links).toEqual(["#/local/album/rec1", "#/local/album/rec2"]);
    const covers = [...document.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    expect(covers.length).toBeGreaterThan(0);
    for (const src of covers) expect(src).toBe(`/api/art/${HASH}?s=320`);
  });

  it("says so when the library has no albums", async () => {
    mount(LocalAlbums, { libraryAlbums: vi.fn(async () => ({ items: [], total: 0 })) });
    expect(await screen.findByText("Nothing here yet.")).toBeTruthy();
  });

  it("shows the failure and retries", async () => {
    const libraryAlbums = vi
      .fn()
      .mockRejectedValueOnce(new Error("unavailable: the local library is still opening"))
      .mockResolvedValue({ items: [album(1)], total: 1 });
    mount(LocalAlbums, { libraryAlbums });
    expect(await screen.findByText(/still opening/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /retry/i }));
    expect(await screen.findByText("Record 1")).toBeTruthy();
  });
});

describe("Local artists", () => {
  it("lists artists as round tiles that open their pages", async () => {
    const libraryArtists = vi.fn(async () => ({
      items: [{ artist: "local:band1", name: "Band" }],
      total: 1,
    }));
    mount(LocalArtists, { libraryArtists });
    expect(await screen.findByText("Band")).toBeTruthy();
    expect(libraryArtists).toHaveBeenCalledWith({
      include_track_artists: false,
      page: { offset: 0, limit: 60 },
    });
    expect(screen.getByRole("link").getAttribute("href")).toBe("#/local/artist/band1");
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

    // A row play holds the header actions until it is sent (TrackList's `preparing`).
    const play = screen.getByRole("button", { name: /^Play$/ }) as HTMLButtonElement;
    await waitFor(() => expect(play.disabled).toBe(false));
    await fireEvent.click(play);
    await waitFor(() => expect(playTracks).toHaveBeenCalledTimes(2));
    expect((playTracks.mock.calls[1] as unknown as [unknown, number])[1]).toBe(0);
  });

  it("adds the whole album to the queue, leaving out what cannot play", async () => {
    const queueAdd = vi.fn(async () => {});
    mount(LocalAlbum, { libraryAlbum: vi.fn(async () => detail), queueAdd }, { id: "rec1" });
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByRole("button", { name: /Add all to queue/i }));
    await waitFor(() => expect(queueAdd).toHaveBeenCalledTimes(1));
    const [items] = queueAdd.mock.calls[0] as unknown as [{ track_id: string }[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
  });
});

describe("A Local artist", () => {
  it("shows its albums and nothing from TIDAL", async () => {
    const libraryArtist = vi.fn(async () => ({
      artist: { artist: "local:band1", name: "Band", art: `local:${HASH}` },
      albums: [album(1), album(2)],
    }));
    mount(LocalArtist, { libraryArtist }, { id: "band1" });
    expect(await screen.findByText("Record 2")).toBeTruthy();
    expect(libraryArtist).toHaveBeenCalledWith("local:band1");
    const links = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(links).toEqual(["#/local/album/rec1", "#/local/album/rec2"]);
  });

  /// A Local artist's own cover stands in for a picture; the hero asks for it at the
  /// artist size, one of the PC's cover steps (`local_art::SIZES`).
  it("asks for its picture at the artist size", async () => {
    const libraryArtist = vi.fn(async () => ({
      artist: { artist: "local:band1", name: "Band", art: `local:${HASH}` },
      albums: [album(1)],
    }));
    mount(LocalArtist, { libraryArtist }, { id: "band1" });
    await screen.findByText("Record 1");
    const images = [...document.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    expect(images).toContain(`/api/art/${HASH}?s=750`);
  });
});
