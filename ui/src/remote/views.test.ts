// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LyricsDto, PageItem, PageSection, RemoteState, Track } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import Lyrics from "./components/Lyrics.svelte";
import Player from "./components/Player.svelte";
import { FRAME_KEY, REMOTE_KEY } from "./context";
import { choose, fakeRemote, mount, type FakeApi } from "./pageFixture";
import Explore from "./pages/Explore.svelte";
import Feed from "./pages/Feed.svelte";
import Playlist from "./pages/Playlist.svelte";
import Songs from "./pages/Songs.svelte";
import TidalPage from "./pages/TidalPage.svelte";
import { noStandIns, openFrame, standInForLayout } from "./playerFixture";

/// Phone views against a fake API: the context every page reads.
function setup(api: FakeApi) {
  const remote = fakeRemote(api);
  const context = new Map<unknown, unknown>([
    [REMOTE_KEY, remote],
    [FRAME_KEY, openFrame()],
  ]);
  return { ...remote, context };
}

function remoteState(patch: Partial<RemoteState> = {}): RemoteState {
  return {
    loggedIn: true,
    playing: true,
    buffering: false,
    current: { trackId: "tidal:1", title: "One", artist: "A", album: "B", cover: null, durationSecs: 200 },
    currentIndex: 0,
    positionMs: 1000,
    durationMs: 200_000,
    volume: 0.5,
    volumeFixed: false,
    shuffle: false,
    repeat: "off",
    queueLen: 3,
    queueRev: 0,
    stream: null,
    bitPerfect: false,
    dspStages: [],
    ...patch,
  };
}

function track(id: number, title = `Song ${id}`): Track {
  return {
    id,
    title,
    duration: 200,
    explicit: false,
    artists: [{ id: 9, name: "Artist" }],
    album: { id: 7, title: "Album", cover: null },
  } as unknown as Track;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

afterEach(() => {
  cleanup();
  noStandIns();
  sessionStorage.clear();
});

describe("state events for the same track", () => {
  it("do not refetch or blank the lyrics", async () => {
    const lyrics: LyricsDto = { track_id: "tidal:1", source: "tidal", synced: false, rtl: false, lines: [{ time_ms: null, text: "la la" }] };
    const getLyrics = vi.fn(async () => lyrics);
    const { context } = setup({ getLyrics });
    const current = remoteState().current!;
    const view = render(Lyrics, { props: { track: current }, context });
    await screen.findByText("la la");
    // A pause or volume change re-sends the whole state: a new object, same track.
    await view.rerender({ track: { ...current } });
    await sleep(0);
    expect(getLyrics).toHaveBeenCalledTimes(1);
    expect(screen.getByText("la la")).toBeTruthy();
  });

  it("keep the player's artist and album links", async () => {
    standInForLayout();
    const getTrack = vi.fn(async (id: number) => track(id, "One"));
    const { store, context } = setup({ getTrack });
    store.applyState(remoteState(), true);
    render(Player, { props: { near: true, onsettle: () => {} }, context });
    await waitFor(() => expect(screen.getByRole("link", { name: "A" })).toBeTruthy());
    store.applyState(remoteState({ playing: false }), false);
    await sleep(0);
    expect(getTrack).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("link", { name: "A" })).toBeTruthy();
  });
});

describe("Home", () => {
  it("has its three lists, and no Explore, which is a tab", async () => {
    const mix = { id: "m1", title: "My Mix 1", sub_title: "A, B", images: null };
    const { context } = setup({
      getHome: async () => [{ title: "For the evening", kind: "ALBUM_LIST", items: [{ id: "5", title: "Loud", item_type: "ALBUM" }] }],
      getFavoriteMixes: async () => [mix] as never,
    });
    const view = render(Feed, { props: { source: "home" }, context });
    const lists = screen.getByRole("navigation");
    expect([...lists.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(["#/home", "#/foryou", "#/mixes"]);
    expect(lists.querySelector("[aria-current]")?.textContent?.trim()).toBe("Home");
    await screen.findByText("Loud");
    await view.rerender({ source: "mixes" });
    await screen.findByText("My Mix 1");
    expect(screen.queryByText("Loud")).toBeNull();
  });
});

describe("Explore", () => {
  const link = (title: string, path: string): PageItem => ({ id: "", title, item_type: "PAGE_LINKS", api_path: path });
  const explore: PageSection[] = [
    {
      title: "Featured",
      kind: "FEATURED_PROMOTIONS",
      items: [
        { id: "12", title: "An album", item_type: "ALBUM" },
        { ...link("Rising", "pages/rising"), item_type: "CATEGORY_PAGES" },
        { id: "", title: "A story", item_type: "EXTURL", url: "https://tidal.com/magazine/a-story" },
      ],
    },
    { title: "Genres", kind: "PAGE_LINKS_CLOUD", items: [link("Hip-Hop", "pages/genre_hip_hop"), link("Pop", "pages/genre_pop")] },
    { title: "Videos", kind: "PAGE_LINKS_CLOUD", items: [link("Music videos", "pages/videos")] },
  ];

  afterEach(() => {
    location.hash = "";
  });

  // TIDAL sends genres and moods without artwork: they were blank, dead cards.
  it("shows genres as name tiles that open their page", async () => {
    const { context } = setup({ getExplore: async () => explore });
    render(Explore, { context });
    const genres = await screen.findByRole("list", { name: "Genres" });
    expect([...genres.querySelectorAll("button")].map((b) => [b.textContent?.trim(), b.disabled])).toEqual([
      ["Hip-Hop", false],
      ["Pop", false],
    ]);
    await fireEvent.click(screen.getByRole("button", { name: "Hip-Hop" }));
    expect(location.hash).toBe("#/page/genre_hip_hop/Hip-Hop");
  });

  it("makes way for what you search, and is back at once when nothing is typed", async () => {
    const getExplore = vi.fn(async () => explore);
    const list = { items: [], total: 0, limit: 20, offset: 0 };
    const answer = async () => ({ tracks: { ...list, items: [track(4, "Found")] }, albums: list, artists: list, playlists: list });
    const { context, search } = setup({ getExplore, search: answer });
    render(Explore, { context });
    const genres = await screen.findByRole("list", { name: "Genres" });
    search.type("fou");
    await waitFor(() => expect(genres.closest("[hidden]")).not.toBeNull());
    await screen.findByRole("button", { name: "Play Found by Artist" });
    search.type("");
    await waitFor(() => expect(genres.closest("[hidden]")).toBeNull());
    expect(screen.queryByText("Found")).toBeNull();
    expect(getExplore).toHaveBeenCalledTimes(1);
  });

  it("leaves out video pages and has no dead promotions", async () => {
    const { context } = setup({ getExplore: async () => explore });
    render(Explore, { context });
    await screen.findByText("Genres");
    expect(screen.queryByText("Videos")).toBeNull();
    const hrefOf = (name: string) => screen.getByRole("link", { name }).getAttribute("href");
    expect(hrefOf("An album")).toBe("#/album/12");
    expect(hrefOf("Rising")).toBe("#/page/rising/Rising");
    expect(hrefOf("A story")).toBe("https://tidal.com/magazine/a-story");
    expect(document.querySelectorAll("button:disabled")).toHaveLength(0);
  });

  it("opens a genre's page under its name, with its own links", async () => {
    const getPage = vi.fn(async () => [
      { title: "Albums", kind: "ALBUM_LIST", items: [{ id: "5", title: "Loud", item_type: "ALBUM" }] },
      { title: "More", kind: "PAGE_LINKS", items: [link("Trap", "pages/genre_trap")] },
      { title: "Empty", kind: "ALBUM_LIST", items: [] },
    ]);
    const { context } = setup({ getPage });
    render(TidalPage, { props: { path: "pages/genre_hip_hop", title: "Hip-Hop" }, context });
    expect(screen.getByRole("heading", { level: 1, name: "Hip-Hop" })).toBeTruthy();
    expect(await screen.findByRole("link", { name: "Loud" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Trap" })).toBeTruthy();
    expect(screen.queryByText("Empty")).toBeNull();
    expect(getPage).toHaveBeenCalledWith("pages/genre_hip_hop");
  });
});

/// Opens the search among the page's keys, and types.
async function look(query: string) {
  await fireEvent.click(await screen.findByRole("button", { name: "Filter tracks" }));
  await fireEvent.input(screen.getByRole("searchbox", { name: "Filter tracks" }), { target: { value: query } });
}

/// A TIDAL-like list: `total` counts every row, but `items` leaves the
/// unavailable ones out (they are never returned).
function tidalList(total: number, unavailable: Set<number>, titleOf: (i: number) => string) {
  const offsets: number[] = [];
  const fetch = vi.fn(async (offset: number, limit: number) => {
    offsets.push(offset);
    await sleep(0);
    const items: Track[] = [];
    for (let i = offset; i < Math.min(total, offset + limit); i++) {
      if (!unavailable.has(i)) items.push(track(i + 1, titleOf(i)));
    }
    return { items, total, offset, limit };
  });
  return { fetch, offsets };
}

// Issue #4's library: 3,119 playable favorites and 248 unavailable ones, which
// sit together (one import), between the newest match and the older ones.
const VEILS = [5, 1500, 1800, 2200, 2600, 3300];
const veilTitle = (i: number) => (VEILS.includes(i) ? `Veil ${i}` : `Song ${i}`);

describe("paged lists", () => {
  it("a filter covers favorites past a run of unavailable tracks", { timeout: 20_000 }, async () => {
    const run = new Set(Array.from({ length: 248 }, (_, k) => 1000 + k));
    const { fetch, offsets } = tidalList(3367, run, veilTitle);
    mount(Songs, { getFavoriteTracksPage: fetch }, { of: "tidal" });
    await look("veil");
    await screen.findByText("Veil 3300", {}, { timeout: 15_000 });
    await waitFor(() => expect(screen.queryByText("Loading all tracks…")).toBeNull());
    for (const i of VEILS) expect(screen.getByText(`Veil ${i}`)).toBeTruthy();
    // Every window once, each advancing by the page size.
    expect(offsets).toEqual(Array.from({ length: 34 }, (_, k) => k * 100));
  });

  it("scattered unavailable tracks neither repeat nor drop rows", { timeout: 20_000 }, async () => {
    // Smaller than issue #4's list: "Add all" renders every row in jsdom.
    const scattered = new Set(Array.from({ length: 248 }, (_, k) => 7 + k * 5));
    const { fetch } = tidalList(1367, scattered, (i) => `Song ${i}`);
    const enqueue = vi.fn(async () => {});
    const { actions } = mount(Songs, { getFavoriteTracksPage: fetch }, { of: "tidal" }).fake;
    actions.enqueue = enqueue;
    await screen.findByText("Song 0");
    await fireEvent.click(screen.getByRole("button", { name: "More for Tracks" }));
    void choose({ actions }, "Add all to queue");
    await waitFor(() => expect(enqueue).toHaveBeenCalledTimes(1), { timeout: 15_000 });
    const rows = (enqueue.mock.calls[0] as unknown as [{ trackId: string }[]])[0];
    expect(rows).toHaveLength(1367 - 248);
    expect(new Set(rows.map((row) => row.trackId)).size).toBe(rows.length);
  });

  // Issue #7: a tap queued only the pages scrolled so far, so with shuffle on
  // the queue was the newest favorites mixed up.
  it("a tapped row plays the whole list, not the pages scrolled so far", { timeout: 20_000 }, async () => {
    const gap = new Set(Array.from({ length: 40 }, (_, k) => 150 + k));
    const { fetch } = tidalList(450, gap, (i) => `Song ${i}`);
    const playPageItems = vi.fn(async () => {});
    const { context } = setup({ getFavoriteTracksPage: fetch, playPageItems });
    render(Songs, { props: { of: "tidal" }, context });
    await fireEvent.click(await screen.findByRole("button", { name: "Play Song 10 by Artist" }));
    await waitFor(() => expect(playPageItems).toHaveBeenCalledTimes(1), { timeout: 15_000 });
    const [items, start, shuffle] = playPageItems.mock.calls[0] as unknown as [{ id: number }[], number, boolean];
    expect(items).toHaveLength(450 - 40);
    expect(items[start].id).toBe(11);
    expect(shuffle).toBe(false);
  });

  it("a tapped filter match plays it, then the rest of the list", { timeout: 20_000 }, async () => {
    const { fetch } = tidalList(450, new Set(), veilTitle);
    const playPageItems = vi.fn(async () => {});
    mount(Songs, { getFavoriteTracksPage: fetch, playPageItems }, { of: "tidal" });
    await look("veil");
    await fireEvent.click(await screen.findByRole("button", { name: "Play Veil 5 by Artist" }));
    await waitFor(() => expect(playPageItems).toHaveBeenCalledTimes(1), { timeout: 15_000 });
    const [items, start] = playPageItems.mock.calls[0] as unknown as [{ id: number }[], number];
    expect(items).toHaveLength(450);
    expect(items[start].id).toBe(6);
  });

  it("a playlist keeps a track that is in it twice", async () => {
    const getPlaylistTracksPage = vi.fn(async (_id: string, offset: number, limit: number) => ({
      items: offset === 0 ? [track(1, "Twice"), track(2, "Once"), track(1, "Twice")] : [],
      total: 3,
      offset,
      limit,
    }));
    const getPlaylist = vi.fn(async () => ({ uuid: "abc", title: "Mine", numberOfTracks: 3 }));
    const { context } = setup({ getPlaylistTracksPage, getPlaylist });
    render(Playlist, { props: { id: "abc" }, context });
    await screen.findByText("Once");
    expect(screen.getAllByText("Twice")).toHaveLength(2);
    expect(getPlaylistTracksPage).toHaveBeenCalledTimes(1);
  });
});

describe("play", () => {
  const rows = (count: number) =>
    Array.from({ length: count }, (_, i) => ({
      trackId: `tidal:${i + 1}` as const,
      title: `Song ${i}`,
      artist: "Artist",
      album: "Album",
      cover: null,
      duration: 200,
      explicit: false,
      artistId: 9,
      albumId: 7,
    }));

  it("keeps a start past the 5,000-track cap on the tapped track", async () => {
    const playPageItems = vi.fn(async () => {});
    const actions = new RemoteActions({ playPageItems } as unknown as RemoteApi);
    await actions.play(rows(7000), 6000);
    const [items, start] = playPageItems.mock.calls[0] as unknown as [{ id: number }[], number];
    expect(items).toHaveLength(5000);
    expect(items[start].id).toBe(6001);
  });

  it("sends the first 5,000 for a start inside the cap", async () => {
    const playPageItems = vi.fn(async () => {});
    const actions = new RemoteActions({ playPageItems } as unknown as RemoteApi);
    await actions.play(rows(7000), 10);
    const [items, start] = playPageItems.mock.calls[0] as unknown as [{ id: number }[], number];
    expect(items[0].id).toBe(1);
    expect(items).toHaveLength(5000);
    expect(start).toBe(10);
  });
});
