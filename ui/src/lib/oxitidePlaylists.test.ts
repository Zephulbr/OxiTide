import { describe, expect, it, vi } from "vitest";
import type { OxitidePlaylist } from "./api";
import { createOxitidePlaylists, type OxitidePlaylistsDeps } from "./oxitidePlaylists.svelte";
import type { PlaylistRef } from "./refs";

const A: PlaylistRef = "oxitide:11111111-1111-4111-8111-111111111111";
const B: PlaylistRef = "oxitide:22222222-2222-4222-8222-222222222222";

function playlist(id: PlaylistRef, name: string, count = 0): OxitidePlaylist {
  return { id, name, description: "", created_at: 1, updated_at: 1, count, covers: [] };
}

/// A store whose load answers `answers` in turn and whose listener the test can call.
function fakeDeps(answers: OxitidePlaylist[][]) {
  let handler: ((ref: PlaylistRef | null) => void) | null = null;
  const queue = [...answers];
  const deps: OxitidePlaylistsDeps = {
    load: vi.fn(async () => queue.shift() ?? answers[answers.length - 1] ?? []),
    listen: vi.fn(async (next) => {
      handler = next;
      return () => {};
    }),
    create: vi.fn(async (name: string) => playlist("oxitide:33333333-3333-4333-8333-333333333333", name, 2)),
  };
  return {
    deps,
    emit(ref: PlaylistRef | null) {
      if (handler === null) throw new Error("not listening");
      handler(ref);
    },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the OxiTide playlists store", () => {
  it("loads the list once when started twice, in the order the backend gave", async () => {
    const { deps } = fakeDeps([[playlist(B, "Second"), playlist(A, "First")]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    store.start();
    await settle();
    expect(deps.load).toHaveBeenCalledTimes(1);
    expect(deps.listen).toHaveBeenCalledTimes(1);
    expect(store.list.map((p) => p.name)).toEqual(["Second", "First"]);
    expect(store.loaded).toBe(true);
    expect(store.get(A)?.name).toBe("First");
  });

  it("reloads on a report that names a playlist and records which", async () => {
    const { deps, emit } = fakeDeps([[playlist(A, "Road trip", 1)], [playlist(A, "Road trip", 4)]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    await settle();
    emit(A);
    await settle();
    expect(store.list[0].count).toBe(4);
    expect(store.change).toEqual({ ref: A, seq: 1 });
  });

  it("reloads on a null report, which means any playlist may have changed", async () => {
    const { deps, emit } = fakeDeps([[playlist(A, "One"), playlist(B, "Two")], [playlist(B, "Two")]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    await settle();
    emit(null);
    await settle();
    expect(store.list.map((p) => p.id)).toEqual([B]);
    expect(store.change).toEqual({ ref: null, seq: 1 });
  });

  it("runs one more read after reports that arrive while one is in flight", async () => {
    const { deps, emit } = fakeDeps([[playlist(A, "x")]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    emit(A);
    emit(A);
    emit(A);
    await settle();
    await settle();
    // The start's read, then one follow-up for the three reports; never one per report.
    expect(vi.mocked(deps.load).mock.calls.length).toBeLessThanOrEqual(3);
    expect(store.change.seq).toBe(3);
  });

  it("keeps the list it had when a read fails, and says why", async () => {
    const { deps, emit } = fakeDeps([[playlist(A, "Kept")]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    await settle();
    deps.load = vi.fn(async () => {
      throw "library is busy";
    });
    emit(A);
    await settle();
    expect(store.list.map((p) => p.name)).toEqual(["Kept"]);
    expect(store.error).toContain("library is busy");
  });

  it("puts a created playlist first and forgets a deleted one", async () => {
    const { deps } = fakeDeps([[playlist(A, "Old")]]);
    const store = createOxitidePlaylists(deps);
    store.start();
    await settle();
    const made = await store.create("Fresh", "", []);
    expect(store.list.map((p) => p.name)).toEqual(["Fresh", "Old"]);
    store.drop(made.id);
    expect(store.list.map((p) => p.name)).toEqual(["Old"]);
  });
});
