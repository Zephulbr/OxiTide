// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FavoriteRefs, TrackSummary } from "../lib/api";
import { fromSummary, type RowTrack } from "./convert";
import { Hearts } from "./hearts.svelte";
import { choose, fakeRemote, LOCAL, mount, source, TIDAL, type FakeApi } from "./pageFixture";
import LocalAlbum from "./pages/LocalAlbum.svelte";
import LocalArtist from "./pages/LocalArtist.svelte";
import Songs from "./pages/Songs.svelte";

/// Hearts for both sources (RM2-D26). `keyBar.test.ts` has an album of TIDAL's.

const none: FavoriteRefs = { tracks: [], albums: [], artists: [] };
const summary = (n: number, patch: Partial<TrackSummary> = {}): TrackSummary => ({
  track: `local:t${n}`,
  title: `Song ${n}`,
  artist: "Band",
  artists: [{ ref: "local:band1", name: "Band" }],
  album: "Record",
  album_ref: "local:rec1",
  duration_secs: 100,
  available: true,
  ...patch,
});

function hearts(api: FakeApi = {}, sources = { tidal: true, local: true }) {
  const calls = {
    getFavoriteIds: vi.fn(async () => ({ tracks: [1, 2], albums: [5], artists: [], playlists: [] })),
    getFavoriteRefs: vi.fn(async (_source: string) => ({ tracks: ["local:t1"], albums: [], artists: ["local:band1"] })),
    setFavorite: vi.fn(async (_item: unknown, _favorite: boolean) => {}),
    setFavoriteTrack: vi.fn(async (_id: number, _favorite: boolean) => {}),
  };
  return { api: calls, all: new Hearts({ ...calls, ...api } as never, sources) };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("hearts", () => {
  it("are read once from every source there is", async () => {
    const { api, all } = hearts();
    await Promise.all([all.ensure(), all.ensure()]);
    expect([...all.tracks].sort()).toEqual(["local:t1", "tidal:1", "tidal:2"]);
    expect([[...all.albums], [...all.artists]]).toEqual([["tidal:5"], ["local:band1"]]);
    expect(api.getFavoriteIds).toHaveBeenCalledOnce();
    expect(api.getFavoriteRefs.mock.calls).toEqual([["local"]]);
  });

  it("leave a source that is off alone, and read it when it comes", async () => {
    const sources = { tidal: false, local: true };
    const { api, all } = hearts({}, sources);
    await all.ensure();
    expect(api.getFavoriteIds).not.toHaveBeenCalled();
    sources.tidal = true;
    await all.ensure();
    expect(all.tracks.has("tidal:1")).toBe(true);
    expect(api.getFavoriteRefs).toHaveBeenCalledOnce();
  });

  it("are asked for again after a failure, and after the phone was away", async () => {
    const getFavoriteRefs = vi
      .fn()
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce({ ...none, tracks: ["local:t1", "local:t2"] })
      .mockResolvedValue({ ...none, tracks: ["local:t2"] });
    const { all } = hearts({ getFavoriteRefs }, { tidal: false, local: true });
    await all.ensure();
    expect(all.tracks.size).toBe(0);
    await all.ensure();
    expect(all.tracks.size).toBe(2);
    await all.again();
    expect([...all.tracks]).toEqual(["local:t2"]);
  });

  it("change with the PC's, also while the first answer is on its way", async () => {
    let answer: (refs: FavoriteRefs) => void = () => {};
    const getFavoriteRefs = vi
      .fn()
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)))
      .mockResolvedValue({ ...none, tracks: ["local:t9"] });
    const { all } = hearts({ getFavoriteRefs }, { tidal: false, local: true });
    const reading = all.ensure();
    all.heard({ kind: "track", id: "local:t9", favorite: true });
    // What was asked before the change does not know of it.
    answer(none);
    await reading;
    expect([...all.tracks]).toEqual(["local:t9"]);
    all.heard({ kind: "track", id: "local:t9", favorite: false });
    expect(all.tracks.size).toBe(0);
  });

  it("go to the PC by ref for a file and by TIDAL's own call for a song there", async () => {
    const { api, all } = hearts();
    await all.ensure();
    expect(await all.toggle({ kind: "track", ref: "local:t2" })).toBe(true);
    expect(await all.toggle({ kind: "track", ref: "tidal:1" })).toBe(false);
    expect(api.setFavorite.mock.calls).toEqual([[{ kind: "track", ref: "local:t2" }, true]]);
    expect(api.setFavoriteTrack.mock.calls).toEqual([[1, false]]);
  });

  it("come back when the PC could not", async () => {
    const refused = new Error("read-only");
    const { all } = hearts({ setFavorite: vi.fn(async () => Promise.reject(refused)) });
    const turning = all.toggle({ kind: "track", ref: "local:t2" });
    expect(all.tracks.has("local:t2")).toBe(true);
    await expect(turning).rejects.toBe(refused);
    expect(all.tracks.has("local:t2")).toBe(false);
  });
});

describe("a row's menu", () => {
  const menu = (row: RowTrack, api: FakeApi = {}) => {
    const fake = fakeRemote(api, [TIDAL, LOCAL]);
    fake.actions.openTrack(row);
    return fake;
  };
  const labels = (fake: ReturnType<typeof menu>) => fake.actions.sheet!.items.map((it) => it.label);

  it("says for a file whether it is hearted, once the PC has told", async () => {
    const setFavorite = vi.fn(async () => {});
    const fake = menu(fromSummary(summary(1)), { getFavoriteRefs: async () => ({ ...none, tracks: ["local:t1"] }), setFavorite });
    await waitFor(() => expect(labels(fake)).toContain("Remove from favorites"));
    await choose(fake, "Remove from favorites");
    expect(vi.mocked(setFavorite).mock.calls).toEqual([[{ kind: "track", ref: "local:t1" }, false]]);
    expect(fake.actions.toast).toBe("Removed from your collection");
  });

  it("lets a file whose drive is away be hearted and kept in a playlist, but not played", async () => {
    const setFavorite = vi.fn(async () => {});
    const fake = menu(fromSummary(summary(1, { available: false })), { setFavorite });
    const off = fake.actions.sheet!.items.filter((it) => it.disabled).map((it) => it.label);
    expect(off).toEqual(["Play next", "Add to queue"]);
    expect(labels(fake)).toContain("Add to playlist…");
    await choose(fake, "Add to favorites");
    expect(setFavorite).toHaveBeenCalledOnce();
  });
});

describe("a Local album and artist", () => {
  it("have a heart under the title", async () => {
    const setFavorite = vi.fn(async () => {});
    const refs = async () => ({ ...none, albums: ["local:rec1"] });
    const album = { album: "local:rec1", title: "Record", artist: "Band", artists: [], year: null, art: null, compilation: false };
    mount(LocalAlbum, { libraryAlbum: async () => ({ album, tracks: [summary(1)] }), getFavoriteRefs: refs, setFavorite }, { id: "rec1" }, [LOCAL]);
    await fireEvent.click(await screen.findByRole("button", { name: "Remove from favorites" }));
    cleanup();
    const libraryArtist = async () => ({ artist: { artist: "local:band1", name: "Band" }, albums: [] });
    const libraryTracks = async () => ({ items: [summary(1)], total: 1 });
    mount(LocalArtist, { libraryArtist, libraryTracks, setFavorite }, { id: "band1" }, [LOCAL]);
    await fireEvent.click(await screen.findByRole("button", { name: "Add to favorites" }));
    expect(vi.mocked(setFavorite).mock.calls).toEqual([
      [{ kind: "album", ref: "local:rec1" }, false],
      [{ kind: "artist", ref: "local:band1" }, true],
    ]);
  });
});

describe("Only favorites, on the list of all the PC's tracks", () => {
  const key = () => screen.getByRole("button", { name: "Only favorites" });

  it("leaves the hearted ones, the last one first, and shows all again", async () => {
    const libraryTracks = vi.fn(async () => ({ items: [summary(1), summary(2), summary(3)], total: 3 }));
    const getFavoriteRefs = vi.fn(async () => ({ ...none, tracks: ["local:t1", "local:gone", "local:t3"] }));
    const getTrackSummaries = vi.fn(async (refs: string[]) =>
      refs.map((ref) => (ref === "local:gone" ? null : summary(Number(ref.slice(-1))))),
    );
    const playTracks = vi.fn(async () => {});
    mount(Songs, { libraryTracks, getFavoriteRefs, getTrackSummaries, playTracks }, { of: "local" }, [LOCAL]);
    await screen.findByText("Song 2");
    expect(key().getAttribute("aria-pressed")).toBe("false");
    await fireEvent.click(key());
    await waitFor(() => expect(screen.queryByText("Song 2")).toBeNull());
    expect(await screen.findByText("Song 3")).toBeTruthy();
    expect(key().getAttribute("aria-pressed")).toBe("true");
    expect(vi.mocked(getTrackSummaries).mock.calls).toEqual([[["local:t3", "local:gone", "local:t1"]]]);

    // Play plays what is left.
    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledOnce());
    const [items] = playTracks.mock.calls[0] as unknown as [{ track_id: string }[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t3", "local:t1"]);

    await fireEvent.click(key());
    expect(await screen.findByText("Song 2")).toBeTruthy();
  });

  it("says when there are none, and is not on TIDAL's list, which has only those", async () => {
    mount(Songs, { libraryTracks: async () => ({ items: [summary(1)], total: 1 }) }, { of: "local" }, [LOCAL]);
    await screen.findByText("Song 1");
    await fireEvent.click(key());
    expect(await screen.findByText("No favorite tracks yet.")).toBeTruthy();
    cleanup();
    mount(Songs, { getFavoriteTracksPage: async () => ({ items: [], total: 0 }) }, { of: "tidal" }, [TIDAL, source("local")]);
    await screen.findByText("No favorite tracks yet.");
    expect(screen.queryByRole("button", { name: "Only favorites" })).toBeNull();
  });
});
