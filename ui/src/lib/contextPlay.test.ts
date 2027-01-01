import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Track } from "./api";
import type { TrackRow } from "./rows";

vi.mock("./api", () => ({
  api: {
    playTracks: vi.fn(async () => 12),
    queueExtendContext: vi.fn(async () => true),
  },
}));
vi.mock("./rows", () => ({
  rowToQueueItem: (row: TrackRow) => ({ track_id: row.track }),
  trackRows: (list: Track[]) => list.map((t) => ({ track: `tidal:${t.id}`, title: t.title })),
}));
vi.mock("./trackFlags.svelte", () => ({
  trackFlags: {
    filterPlayable: vi.fn(async (items: TrackRow[], start: number) => ({ items, start })),
    filterQueued: vi.fn(async (items: TrackRow[]) => items),
  },
}));
vi.mock("./playSource.svelte", () => {
  const source = {
    from: null as unknown,
    set: vi.fn((from: unknown) => {
      source.from = from;
    }),
  };
  return { playSource: source };
});

import { api } from "./api";
import { claimPlay, createEarlyPlays, extendPlay, restAfter, startPlay, startsEarly } from "./contextPlay";
import type { Pager } from "./pager.svelte";
import { playSource } from "./playSource.svelte";
import { trackFlags } from "./trackFlags.svelte";

const ref = (id: number) => `tidal:${id}` as const;
const row = (id: number) => ({ track: ref(id), title: `T${id}` }) as TrackRow;
const rows = (...ids: number[]) => ids.map(row);
const refsOf = (list: readonly TrackRow[]) => list.map((r) => r.track);
const FROM = { kind: "favorites", name: "Tracks", route: { name: "tracks" } } as const;
const OTHER = { kind: "album", name: "LP", route: { name: "album", id: "tidal:3" } } as const;

beforeEach(() => {
  vi.clearAllMocks();
  (playSource as { from: unknown }).from = null;
});

describe("claimPlay", () => {
  it("a newer claim retires the older one", () => {
    const first = claimPlay();
    expect(first()).toBe(true);
    const second = claimPlay();
    expect(first()).toBe(false);
    expect(second()).toBe(true);
  });
});

describe("restAfter", () => {
  it("is the rest of the list while it starts with the head, repeats included", () => {
    expect(refsOf(restAfter(rows(1, 2), rows(1, 2, 2, 3)))).toEqual([ref(2), ref(3)]);
  });

  it("falls back to the tracks not queued when the list changed", () => {
    expect(refsOf(restAfter(rows(9, 1), rows(1, 2, 9, 3)))).toEqual([ref(2), ref(3)]);
  });
});

describe("startPlay", () => {
  it("plays the filtered list and returns the context", async () => {
    const started = await startPlay(FROM, rows(1, 2, 3), 1);
    expect(started).toEqual({ context: 12, ids: [ref(1), ref(2), ref(3)] });
    expect(api.playTracks).toHaveBeenCalledWith(
      [{ track_id: ref(1) }, { track_id: ref(2) }, { track_id: ref(3) }],
      1,
      false,
    );
    expect(playSource.set).toHaveBeenCalledWith(FROM, [ref(1), ref(2), ref(3)]);
  });

  it("a shuffle starts the shuffled context at the top", async () => {
    await startPlay(FROM, rows(1, 2, 3), 2, { shuffle: true });
    expect(vi.mocked(api.playTracks).mock.calls[0].slice(1)).toEqual([0, true]);
  });

  it("is hidden when the filters hide everything", async () => {
    vi.mocked(trackFlags.filterPlayable).mockResolvedValueOnce(null);
    expect(await startPlay(FROM, rows(1), 0)).toBe("hidden");
    expect(await startPlay(FROM, [], 0)).toBe("hidden");
    expect(api.playTracks).not.toHaveBeenCalled();
  });

  it("gives way to a play claimed while the filters were checked", async () => {
    const isLatest = claimPlay();
    vi.mocked(trackFlags.filterPlayable).mockImplementationOnce((async (items: TrackRow[], start: number) => {
      claimPlay();
      return { items, start };
    }) as never);
    expect(await startPlay(FROM, rows(1), 0, { isLatest })).toBe("superseded");
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(playSource.set).not.toHaveBeenCalled();
  });
});

describe("extendPlay", () => {
  const started = { context: 12, ids: [ref(1), ref(2)] };

  it("adds the rest to the context and credits it to the source", async () => {
    (playSource as { from: unknown }).from = { ...FROM, route: { ...FROM.route } };
    await extendPlay(FROM, started, rows(3, 4));
    expect(api.queueExtendContext).toHaveBeenCalledWith([{ track_id: ref(3) }, { track_id: ref(4) }], 12);
    expect(playSource.set).toHaveBeenCalledWith(FROM, [ref(1), ref(2), ref(3), ref(4)]);
  });

  it("leaves another source's credit alone", async () => {
    (playSource as { from: unknown }).from = OTHER;
    await extendPlay(FROM, started, rows(3));
    expect(api.queueExtendContext).toHaveBeenCalled();
    expect(playSource.set).not.toHaveBeenCalled();
  });

  /// The engine decides, not the claims: a play clicked later that never
  /// started (its load failed) must not cut this queue short.
  it("sends the rest even after a newer claim, and credits it only if it joined", async () => {
    (playSource as { from: unknown }).from = FROM;
    claimPlay();
    vi.mocked(api.queueExtendContext).mockResolvedValueOnce(false);
    await extendPlay(FROM, started, rows(3));
    expect(api.queueExtendContext).toHaveBeenCalledWith([{ track_id: ref(3) }], 12);
    expect(playSource.set).not.toHaveBeenCalled();
  });

  it("is best effort", async () => {
    vi.mocked(api.queueExtendContext).mockRejectedValueOnce(new Error("offline"));
    await expect(extendPlay(FROM, started, rows(3))).resolves.toBeUndefined();
  });
});

/// A pager holding `loaded` tracks of `all`; `finishLoad` completes or fails
/// the pending load. `loadedRows` are its loaded tracks as the page's rows.
function fakePager(all: number[], loaded: number) {
  const dtos = all.map((id) => ({ id, title: `T${id}` }) as Track);
  let release: (ok: boolean) => void = () => {};
  const pager = {
    items: dtos.slice(0, loaded),
    done: false,
    error: "",
    ensureAll: vi.fn(async () => {
      pager.error = "";
      const ok = await new Promise<boolean>((resolve) => (release = resolve));
      if (ok) {
        pager.items = [...dtos];
        pager.done = true;
      } else {
        pager.error = "offline";
      }
    }),
    loadMore: vi.fn(async () => {}),
  };
  return {
    pager,
    loadedRows: rows(...all.slice(0, loaded)),
    finishLoad: (ok: boolean) => release(ok),
    asPager: pager as unknown as Pager,
  };
}

const flush = () => new Promise((r) => setTimeout(r));

describe("createEarlyPlays", () => {
  it("starts early only while the list loads in its own order", () => {
    const { pager, asPager } = fakePager([1, 2], 1);
    expect(startsEarly(asPager, { engaged: false })).toBe(true);
    expect(startsEarly(asPager, { engaged: true })).toBe(false);
    pager.done = true;
    expect(startsEarly(asPager, { engaged: false })).toBe(false);
  });

  it("plays the loaded rows now and adds the rest once loaded", async () => {
    const { loadedRows, finishLoad, asPager } = fakePager([1, 2, 3, 4], 2);
    const early = createEarlyPlays();

    const result = await early.play(asPager, FROM, loadedRows, 1, claimPlay());

    expect(result).toEqual({ context: 12, ids: [ref(1), ref(2)] });
    expect(vi.mocked(api.playTracks).mock.calls[0].slice(0, 2)).toEqual([
      [{ track_id: ref(1) }, { track_id: ref(2) }],
      1,
    ]);
    finishLoad(true);
    await vi.waitFor(() =>
      expect(api.queueExtendContext).toHaveBeenCalledWith([{ track_id: ref(3) }, { track_id: ref(4) }], 12),
    );
  });

  it("finishes the queue on Retry after a failed load", async () => {
    const { pager, loadedRows, finishLoad, asPager } = fakePager([1, 2, 3], 1);
    const early = createEarlyPlays();
    await early.play(asPager, FROM, loadedRows, 0, claimPlay());
    finishLoad(false);
    await flush();
    expect(api.queueExtendContext).not.toHaveBeenCalled();

    early.retry(asPager);
    expect(pager.loadMore).not.toHaveBeenCalled();
    finishLoad(true);
    await vi.waitFor(() =>
      expect(api.queueExtendContext).toHaveBeenCalledWith([{ track_id: ref(2) }, { track_id: ref(3) }], 12),
    );
  });

  it("a Retry on another list just loads it", async () => {
    const first = fakePager([1, 2], 1);
    const other = fakePager([5, 6], 1);
    const early = createEarlyPlays();
    await early.play(first.asPager, FROM, first.loadedRows, 0, claimPlay());
    first.finishLoad(false);
    await flush();

    early.retry(other.asPager);
    expect(other.pager.loadMore).toHaveBeenCalled();
    expect(first.pager.ensureAll).toHaveBeenCalledTimes(1);
  });

  it("does not start a play that a newer one superseded", async () => {
    const { pager, loadedRows, asPager } = fakePager([1, 2], 1);
    const isLatest = claimPlay();
    claimPlay();
    expect(await createEarlyPlays().play(asPager, FROM, loadedRows, 0, isLatest)).toBe("superseded");
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(pager.ensureAll).not.toHaveBeenCalled();
  });
});
