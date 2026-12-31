// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CollectionEntry, OxitidePlaylist, OxitidePlaylistEntry, Playlist, QueueItem, TrackSummary } from "../lib/api";
import type { TrackRef } from "../lib/refs";
import { fromQueueItem } from "./convert";
import { entryRows } from "./oxitide";
import { choose, fakeRemote, LOCAL, mount, source, TIDAL, type FakeApi } from "./pageFixture";
import Library from "./pages/Library.svelte";
import OxitidePlaylistPage from "./pages/OxitidePlaylist.svelte";
import { hrefFor, oxitideRoute, parseHash, tabFor } from "./routes";

/// OxiTide's own playlists (RM2-D26), and *Add to playlist* for both kinds.

const own = (n: number, patch: Partial<OxitidePlaylist> = {}): OxitidePlaylist =>
  ({ id: `oxitide:pl${n}`, name: `Mine ${n}`, description: "", count: 2, updated_at: n, covers: [], ...patch }) as OxitidePlaylist;
const song = (ref: TrackRef, title: string): QueueItem => ({
  track_id: ref,
  title,
  artist: "Band",
  album: "Record",
  duration_secs: 100,
  cover: null,
  artist_refs: [],
  album_id: null,
});
const MIXED = [song("tidal:1", "From TIDAL"), song("local:t1", "From a file")];
const entries = (items: QueueItem[]): OxitidePlaylistEntry[] =>
  items.map((snapshot, i) => ({ position: i, track: snapshot.track_id, snapshot, added_at: 0 }));
const detail = (items: QueueItem[], patch: Partial<OxitidePlaylist> = {}) => ({
  playlist: own(1, { count: items.length, ...patch }),
  entries: { items: entries(items), total: items.length },
});
const found = (...refs: string[]) =>
  vi.fn(async (asked: string[]) => asked.map((ref) => (refs.includes(ref) ? ({ available: true } as TrackSummary) : null)));

const links = () => screen.getAllByRole("link").map((link) => link.getAttribute("href")).slice(3);
const labels = ({ actions }: ReturnType<typeof fakeRemote>) => actions.sheet?.items.map((it) => it.label);

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the address of one of them", () => {
  it("is the part of its ref after the source, and nothing else", () => {
    expect(oxitideRoute("oxitide:pl1")).toEqual({ name: "oxitide", id: "pl1" });
    expect(oxitideRoute("tidal:pl1")).toBeNull();
    expect(oxitideRoute("oxitide:../up")).toBeNull();
    const route = parseHash("#/oxitide/pl1");
    expect([hrefFor(route), tabFor(route)]).toEqual(["#/oxitide/pl1", "#/library"]);
    expect(parseHash("#/oxitide")).toEqual({ name: "home" });
  });
});

describe("the Library's playlists", () => {
  const entry = { kind: "playlist", uuid: "p-1", title: "On TIDAL", numberOfTracks: 3 } as unknown as CollectionEntry;

  it("have OxiTide's first on TIDAL's side, the one that changed last on top", async () => {
    mount(Library, { getCollectionItems: async () => [entry], oxitidePlaylists: async () => [own(1), own(2)] }, {}, [TIDAL, LOCAL]);
    await screen.findByText("On TIDAL");
    expect(links()).toEqual(["#/oxitide/pl2", "#/oxitide/pl1", "#/playlist/p-1"]);
    expect(screen.getAllByText("OxiTide · 2 tracks")).toHaveLength(2);
  });

  it("still have TIDAL's when the PC cannot read its own", async () => {
    mount(Library, { getCollectionItems: async () => [entry], oxitidePlaylists: async () => Promise.reject(new Error("x")) });
    await screen.findByText("On TIDAL");
    expect(links()).toEqual(["#/playlist/p-1"]);
  });

  it("are only OxiTide's on the files' side, which says how to get one", async () => {
    const api = { libraryAlbums: async () => ({ items: [], total: 0 }), oxitidePlaylists: vi.fn(async () => [own(1)]) };
    const { fake } = mount(Library, api, {}, [LOCAL]);
    await fireEvent.click(screen.getByRole("button", { name: "Playlists" }));
    await screen.findByText("Mine 1");
    expect(links()).toEqual(["#/oxitide/pl1"]);
    // One was made on the phone meanwhile.
    api.oxitidePlaylists.mockResolvedValue([]);
    fake.actions.playlistsRev += 1;
    expect(await screen.findByText(/^No OxiTide playlists yet\./)).toBeTruthy();
  });
});

describe("one of OxiTide's playlists", () => {
  const show = (api: FakeApi, list = [TIDAL, LOCAL]) => mount(OxitidePlaylistPage, api, { id: "pl1" }, list);

  it("shows songs from everywhere and plays them by ref, in order", async () => {
    const oxitidePlaylist = vi.fn(async () => detail(MIXED));
    const playTracks = vi.fn(async () => {});
    show({ oxitidePlaylist, getTrackSummaries: found("local:t1"), playTracks });
    await screen.findByText("From a file");
    expect(vi.mocked(oxitidePlaylist).mock.calls).toEqual([["oxitide:pl1", { offset: 0, limit: 100 }]]);
    expect(screen.getByText("OxiTide · 2 tracks · 3:20")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /Play From a file/ }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledOnce());
    const [items, start] = playTracks.mock.calls[0] as unknown as [QueueItem[], number];
    expect([items.map((item) => item.track_id), start]).toEqual([["tidal:1", "local:t1"], 1]);
  });

  it("keeps its TIDAL songs in sight while TIDAL is off, and plays the rest", async () => {
    const playTracks = vi.fn(async () => {});
    show({ oxitidePlaylist: async () => detail(MIXED), getTrackSummaries: found("local:t1"), playTracks }, [
      source("tidal", "signed_out"),
      LOCAL,
    ]);
    expect(await screen.findByText("From TIDAL")).toBeTruthy();
    expect(screen.getAllByText(/Unavailable/)).toHaveLength(1);
    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledOnce());
    const [items] = playTracks.mock.calls[0] as unknown as [QueueItem[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1"]);
  });

  it("asks the PC only about its files, and shows them as they are kept when it cannot say", async () => {
    const getTrackSummaries = found();
    const rows = await entryRows({ getTrackSummaries } as never, true, entries([...MIXED, MIXED[1]]));
    expect(vi.mocked(getTrackSummaries).mock.calls).toEqual([[["local:t1"]]]);
    expect(rows.map((row) => row.available)).toEqual([true, false, false]);
    const failing = { getTrackSummaries: async () => Promise.reject(new Error("busy")) } as never;
    expect((await entryRows(failing, true, entries(MIXED))).map((row) => row.available)).toEqual([true, true]);
  });
});

describe("Add to playlist", () => {
  const TIDALS = [
    { uuid: "p-1", title: "On TIDAL", owned: true },
    { uuid: "p-2", title: "Somebody's", owned: false },
  ] as Playlist[];
  const setup = (api: FakeApi = {}, list = [TIDAL, LOCAL]) => {
    const calls = {
      oxitidePlaylists: vi.fn(async () => [own(1)]),
      oxitidePlaylistAdd: vi.fn(async (_id: string, _items: QueueItem[]) => own(1)),
      getUserPlaylists: vi.fn(async () => TIDALS),
      addPlaylistTracks: vi.fn(async (_id: string, _ids: number[]) => []),
    };
    return { fake: fakeRemote({ ...calls, ...api }, list), calls };
  };
  const rows = MIXED.map(fromQueueItem);

  it("offers OxiTide's and your own on TIDAL, each with its heading", async () => {
    const { fake } = setup();
    await fake.actions.pickPlaylist(rows);
    expect(labels(fake)).toEqual(["Mine 1", "On TIDAL"]);
    expect(fake.actions.sheet!.items.map((it) => it.group)).toEqual(["OxiTide playlists", "TIDAL playlists"]);
  });

  it("keeps a song from anywhere in OxiTide's, with its links", async () => {
    const { fake, calls } = setup();
    await fake.actions.pickPlaylist(rows);
    await choose(fake, "Mine 1");
    const [id, items] = calls.oxitidePlaylistAdd.mock.calls[0];
    expect([id, items.map((item) => item.track_id)]).toEqual(["oxitide:pl1", ["tidal:1", "local:t1"]]);
    expect(items[0]).toHaveProperty("artist_refs");
    expect([fake.actions.toast, fake.actions.playlistsRev]).toEqual(["Added to Mine 1", 1]);
  });

  it("adds TIDAL's songs to TIDAL's, and says what stayed out", async () => {
    const { fake, calls } = setup();
    await fake.actions.pickPlaylist(rows);
    await choose(fake, "On TIDAL");
    expect(calls.addPlaylistTracks.mock.calls).toEqual([["p-1", [1]]]);
    expect(fake.actions.toast).toBe("Added to On TIDAL, without 1 track that isn't on TIDAL");
    // The second time the PC is not asked for TIDAL's again.
    await fake.actions.pickPlaylist(rows.slice(0, 1));
    await choose(fake, "On TIDAL");
    expect(fake.actions.toast).toBe("Added to On TIDAL");
    expect(calls.getUserPlaylists).toHaveBeenCalledOnce();
  });

  it.each([
    ["a file", rows.slice(1), [TIDAL, LOCAL]],
    ["anything while TIDAL is off", rows, [source("tidal", "signed_out"), LOCAL]],
  ])("has only OxiTide's for %s", async (_what, some, list) => {
    const { fake, calls } = setup({}, list);
    await fake.actions.pickPlaylist(some);
    expect(labels(fake)).toEqual(["Mine 1"]);
    expect(calls.getUserPlaylists).not.toHaveBeenCalled();
  });

  it("says so when there is none at all", async () => {
    const { fake } = setup({ oxitidePlaylists: async () => [], getUserPlaylists: async () => [] });
    await fake.actions.pickPlaylist(rows);
    expect(fake.actions.sheet).toBeNull();
    expect(fake.actions.toast).toBe("You have no playlists of your own yet.");
  });

  it("does not come up again when it was closed while TIDAL's were on their way", async () => {
    let answer: (playlists: Playlist[]) => void = () => {};
    const { fake } = setup({ getUserPlaylists: () => new Promise<Playlist[]>((resolve) => (answer = resolve)) });
    const opening = fake.actions.pickPlaylist(rows);
    await waitFor(() => expect(labels(fake)).toEqual(["Mine 1", "Loading…"]));
    fake.actions.sheet = null;
    answer(TIDALS);
    await opening;
    expect(fake.actions.sheet).toBeNull();
  });
});
