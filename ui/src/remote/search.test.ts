// @vitest-environment jsdom
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";
import type { SearchHits, SearchResults } from "../lib/api";
import { fakeRemote, keepsThings, LOCAL, TIDAL, type FakeApi } from "./pageFixture";
import { fromLocal, kindsIn } from "./search.svelte";

const none = { items: [], total: 0, limit: 20, offset: 0 };

function results(patch: Record<string, unknown[]> = {}): SearchResults {
  const kinds = Object.fromEntries(Object.entries(patch).map(([kind, items]) => [kind, { ...none, items }]));
  return { tracks: none, albums: none, artists: none, playlists: none, ...kinds } as unknown as SearchResults;
}

const track = (id: number, title: string) => ({ id, title, duration: 200, explicit: false, artists: [{ id: 9, name: "Artist" }], album: null });

function hits(patch: Partial<SearchHits> = {}): SearchHits {
  return { tracks: [], albums: [], artists: [], ...patch } as SearchHits;
}

const over = (api: FakeApi) => fakeRemote(api, [TIDAL, LOCAL]).search;

beforeEach(() => {
  vi.useFakeTimers();
  keepsThings();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  sessionStorage.clear();
});

const rest = () => vi.advanceTimersByTimeAsync(400);

describe("a search from the phone", () => {
  it("waits for the typing to rest, and shows the last answer until the next is there", async () => {
    const asked = vi.fn(async (query: string) => results({ tracks: [track(1, query)] }));
    const search = over({ search: asked });
    for (const text of ["v", "ve", "vei"]) search.type(text);
    expect([search.busy, asked.mock.calls.length]).toEqual([true, 0]);
    await rest();
    expect(asked.mock.calls).toEqual([["vei"]]);
    expect([search.busy, search.found?.tracks[0].title]).toEqual([false, "vei"]);
    search.type("veil");
    expect(search.found?.tracks[0].title).toBe("vei");
    await rest();
    expect(search.found?.tracks[0].title).toBe("veil");
    search.type("");
    expect([search.asking, search.found, search.busy]).toEqual([false, null, false]);
  });

  it("asks each source once for the same words", async () => {
    const tidal = vi.fn(async () => results({ tracks: [track(1, "From TIDAL")] }));
    const local = vi.fn(async () => hits({ artists: [{ artist: "local:a", name: "Low Orbit" }] }));
    const search = over({ search: tidal, searchLocal: local });
    search.type("low orbit");
    await rest();
    search.use("local");
    search.look();
    expect(search.found).toBeNull();
    await rest();
    expect(local).toHaveBeenCalledWith("low orbit", 50);
    expect(kindsIn(search.found!)).toEqual(["artists"]);
    search.use("tidal");
    search.look();
    expect(search.found?.tracks[0].title).toBe("From TIDAL");
    expect([tidal.mock.calls.length, local.mock.calls.length]).toEqual([1, 1]);
  });

  it("drops the chosen kind when the next answer has none of it", async () => {
    const search = over({
      search: async (query: string) => (query === "one" ? results({ tracks: [track(1, "x")], artists: [{ id: 1, name: "One" }] }) : results({ tracks: [track(2, "y")] })),
    });
    search.type("one");
    await rest();
    search.kind = "artists";
    search.type("two");
    await rest();
    expect(search.kind).toBeNull();
  });

  it("says what went wrong, and asks again when told to", async () => {
    const asked = vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValue(results({ tracks: [track(1, "x")] }));
    const search = over({ search: asked });
    search.run("x");
    await rest();
    expect([search.error, search.busy]).toEqual(["offline", false]);
    search.look();
    expect(search.error).toBe("");
    await rest();
    expect(search.found?.tracks).toHaveLength(1);
  });

  it("is there again after a reload, in the same source", () => {
    const search = over({});
    search.type("veil");
    search.use("local");
    const again = over({});
    expect([again.query, again.source]).toEqual(["veil", "local"]);
    // Local was switched off on the PC meanwhile.
    expect(fakeRemote({}, [TIDAL]).search.source).toBe("tidal");
  });
});

describe("the last searches", () => {
  it("are eight, the newest first, each once, and kept", () => {
    const search = over({ search: async () => results() });
    for (let i = 1; i <= 9; i += 1) {
      search.run(`Query ${i}`);
      search.remember();
    }
    search.run("  quéry 5 ");
    search.remember();
    const kept = ["quéry 5", "Query 9", "Query 8", "Query 7", "Query 6", "Query 4", "Query 3", "Query 2"];
    expect(search.recent).toEqual(kept);
    search.forget("Query 9");
    expect(over({}).recent).toEqual(kept.filter((it) => it !== "Query 9"));
  });

  it("survive a phone that kept something else under the name", () => {
    localStorage.setItem("oxi.searches", '["a", 3, null, "b"]');
    expect(over({}).recent).toEqual(["a", "b"]);
    localStorage.setItem("oxi.searches", "{");
    expect(over({}).recent).toEqual([]);
  });
});

describe("the PC's own index", () => {
  const artist = { artist: "local:a", name: "Björk" } as const;
  const album = { album: "local:b", title: "Post", artist: "Björk", compilation: false } as const;

  it("has a best match only for a name that was typed in full", () => {
    expect(fromLocal(hits({ artists: [artist], albums: [album] }), "bjork").best).toMatchObject({ kind: "artist" });
    expect(fromLocal(hits({ artists: [artist], albums: [album] }), "POST").best).toMatchObject({ kind: "album" });
    expect(fromLocal(hits({ artists: [artist], albums: [album] }), "bjo").best).toBeNull();
  });

  it("tells what it corrected, and matches that", () => {
    const found = fromLocal(hits({ artists: [artist], corrected: "björk" }), "bjrok");
    expect([found.corrected, found.best?.kind]).toEqual(["björk", "artist"]);
  });
});
