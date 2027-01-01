import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import type { TrackRef } from "./refs";
import { createTrackFlags, remapStart } from "./trackFlags.svelte";

vi.mock("./api", () => ({
  api: {
    getConfig: vi.fn(),
    getTrackFlags: vi.fn(),
  },
}));

/// The store is keyed by ref; a TIDAL catalogue row still walks in with its
/// numeric id and is converted at the boundary.
function track(id: number, explicit = false): { track_id: TrackRef; explicit: boolean } {
  return { track_id: `tidal:${id}`, explicit };
}

beforeEach(() => {
  vi.mocked(api.getConfig).mockResolvedValue({
    content: { block_explicit: false, block_ai: false, show_labels: true },
  } as never);
  vi.mocked(api.getTrackFlags).mockReset();
});

describe("remapStart", () => {
  it("follows the original track or the next kept one", () => {
    expect(remapStart([1, 2, 3], [1, 2, 3], 2)).toBe(2);
    expect(remapStart([1, 2, 3], [2, 3], 0)).toBe(0);
    expect(remapStart([1, 2, 3], [1, 3], 1)).toBe(1);
    expect(remapStart([1, 2, 3], [1, 2], 2)).toBe(1);
    expect(remapStart([1, 2], [1], 99)).toBe(0);
  });
});

describe("filterPlayable", () => {
  it("keeps everything and skips the network when filters are off", async () => {
    const store = createTrackFlags();
    const result = await store.filterPlayable([track(1, true), track(2)], 1);
    expect(result?.items.map((t) => t.track_id)).toEqual(["tidal:1", "tidal:2"]);
    expect(result?.start).toBe(1);
    expect(api.getTrackFlags).not.toHaveBeenCalled();
  });

  it("drops explicit tracks when only that filter is on", async () => {
    const store = createTrackFlags();
    store.setContentFlags(true, false);
    const result = await store.filterPlayable([track(1, true), track(2)], 1);
    expect(result?.items.map((t) => t.track_id)).toEqual(["tidal:2"]);
    expect(result?.start).toBe(0);
    expect(api.getTrackFlags).not.toHaveBeenCalled();
  });

  it("enriches and drops AI tracks when that filter is on", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([
      { track_id: 1, explicit: false, ai: true },
      { track_id: 2, explicit: false, ai: false },
    ]);
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    const result = await store.filterPlayable([track(1), track(2)], 0);
    expect(api.getTrackFlags).toHaveBeenCalledTimes(1);
    expect(vi.mocked(api.getTrackFlags).mock.calls[0][0].sort()).toEqual([1, 2]);
    expect(result?.items.map((t) => t.track_id)).toEqual(["tidal:2"]);
  });

  /// A ref from another source has no TIDAL flags; it stays unknown and the
  /// filters fail open.
  it("fails open for another source and never asks TIDAL about it", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([]);
    const store = createTrackFlags();
    store.setContentFlags(true, true);
    const mixed = [track(1), { track_id: "local:f3k9a" as TrackRef, explicit: undefined }, track(2)];
    const result = await store.filterPlayable(mixed, 0);
    expect(result?.items.map((t) => t.track_id)).toEqual(["tidal:1", "local:f3k9a", "tidal:2"]);
    expect(api.getTrackFlags).toHaveBeenCalledWith([1, 2]);
  });

  it("starts from a local file without asking TIDAL first", async () => {
    vi.mocked(api.getTrackFlags).mockReturnValue(new Promise(() => {}));
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    const mixed = [{ track_id: "local:f3k9a" as TrackRef, explicit: undefined }, track(2)];
    expect((await store.filterPlayable(mixed, 0))?.items).toHaveLength(2);
    expect(api.getTrackFlags).not.toHaveBeenCalled();
  });

  it("returns null when everything is filtered", async () => {
    const store = createTrackFlags();
    store.setContentFlags(true, false);
    expect(await store.filterPlayable([track(1, true)], 0)).toBeNull();
  });

  describe("a play waits only for the song it starts with (issue #136)", () => {
    const unblocked = (ids: number[]) => ids.map((id) => ({ track_id: id, explicit: false, ai: false }));
    const longList = Array.from({ length: 1000 }, (_, i) => track(i + 1));

    it("does not look the whole list up first", async () => {
      vi.mocked(api.getTrackFlags).mockImplementation(async (ids) => unblocked(ids));
      const store = createTrackFlags();
      store.setContentFlags(false, true);
      const result = await store.filterPlayable(longList, 500);
      expect(result?.items).toHaveLength(1000);
      expect(result?.start).toBe(500);
      const asked = vi.mocked(api.getTrackFlags).mock.calls.flatMap(([ids]) => ids);
      expect(asked).toEqual(Array.from({ length: 20 }, (_, i) => 501 + i));
    });

    it("does not wait for another list's lookup when its song is known", async () => {
      const store = createTrackFlags();
      store.setContentFlags(false, true);
      vi.mocked(api.getTrackFlags).mockImplementation(async (ids) => unblocked(ids));
      await store.ensure(["tidal:1"]);
      vi.mocked(api.getTrackFlags).mockReturnValue(new Promise(() => {}));
      void store.ensure(["tidal:2", "tidal:3"]);
      expect((await store.filterPlayable([track(1)], 0))?.start).toBe(0);
    }, 1000);

    it("plays without the answer when TIDAL is slow", async () => {
      vi.useFakeTimers();
      try {
        vi.mocked(api.getTrackFlags).mockReturnValue(new Promise(() => {}));
        const store = createTrackFlags();
        store.setContentFlags(false, true);
        let result: unknown = "waiting";
        void store.filterPlayable([track(1), track(2)], 0).then((r) => (result = r?.items.length));
        await vi.advanceTimersByTimeAsync(900);
        expect(result).toBe("waiting");
        await vi.advanceTimersByTimeAsync(200);
        expect(result).toBe(2);
      } finally {
        vi.useRealTimers();
      }
    });

    it("sends plays in the order they were clicked", async () => {
      const store = createTrackFlags();
      store.setContentFlags(false, true);
      vi.mocked(api.getTrackFlags).mockImplementation(async (ids) => unblocked(ids));
      await store.ensure(["tidal:2"]);
      let answer = () => {};
      vi.mocked(api.getTrackFlags).mockImplementation(
        (ids) => new Promise((resolve) => (answer = () => resolve(unblocked(ids)))),
      );
      const sent: number[] = [];
      // The older play's caller has more to do before it sends its play.
      const older = store.filterPlayable([track(1)], 0).then(async () => {
        for (let i = 0; i < 10; i++) await Promise.resolve();
        sent.push(1);
      });
      const newer = store.filterPlayable([track(2)], 0).then(() => sent.push(2));
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(sent).toEqual([]);
      answer();
      await Promise.all([older, newer]);
      expect(sent).toEqual([1, 2]);
    });
  });

  it("fails open when enrichment rejects", async () => {
    vi.mocked(api.getTrackFlags).mockRejectedValue(new Error("offline"));
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    const result = await store.filterPlayable([track(1), track(2)], 0);
    expect(result?.items.map((t) => t.track_id)).toEqual(["tidal:1", "tidal:2"]);
  });
});

describe("filterQueued", () => {
  it("looks every track up before they join the queue", async () => {
    vi.mocked(api.getTrackFlags).mockImplementation(async (ids) =>
      ids.map((id) => ({ track_id: id, explicit: false, ai: id === 30 })),
    );
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    const kept = await store.filterQueued(Array.from({ length: 40 }, (_, i) => track(i + 1)));
    expect(kept).toHaveLength(39);
    expect(kept.some((t) => t.track_id === "tidal:30")).toBe(false);
    expect(await store.filterQueued([track(30)])).toEqual([]);
  });
});

describe("ensure", () => {
  it("shares one request between same-tick callers", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([
      { track_id: 1, explicit: false, ai: false },
      { track_id: 2, explicit: false, ai: false },
    ]);
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    await Promise.all([store.ensure(["tidal:1"]), store.ensure(["tidal:2"])]);
    expect(api.getTrackFlags).toHaveBeenCalledTimes(1);
    const batch = vi.mocked(api.getTrackFlags).mock.calls[0][0].sort();
    expect(batch).toEqual([1, 2]);
  });

  it("does nothing when the AI filter and labels are off", async () => {
    const store = createTrackFlags();
    store.setShowLabels(false);
    await store.ensure(["tidal:1", "tidal:2"]);
    expect(api.getTrackFlags).not.toHaveBeenCalled();
  });

  it("does not re-request ids whose flags came back unknown", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([{ track_id: 1, explicit: null, ai: null }]);
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    await store.ensure(["tidal:1"]);
    await store.ensure(["tidal:1"]);
    expect(api.getTrackFlags).toHaveBeenCalledTimes(1);
  });

  it("still fetches after recordTracks seeds only explicit", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([{ track_id: 1, explicit: true, ai: false }]);
    const store = createTrackFlags();
    store.setContentFlags(false, true);
    store.recordTracks([track(1, true)]);
    await store.ensure(["tidal:1"]);
    expect(api.getTrackFlags).toHaveBeenCalledTimes(1);
    expect(store.isBlocked(track(1, true))).toBe(false);
  });
});

describe("labels", () => {
  it("fetches flags for tagging when the AI filter is off but labels are on", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([
      { track_id: 1, explicit: true, ai: true },
    ]);
    const store = createTrackFlags();
    await store.ensure(["tidal:1"]);
    expect(api.getTrackFlags).toHaveBeenCalledTimes(1);
    expect(store.labels(track(1))).toEqual(["explicit", "ai"]);
    expect(store.isBlocked(track(1))).toBe(false);
  });

  it("reports no AI labels and makes no request when showLabels is off", async () => {
    vi.mocked(api.getTrackFlags).mockResolvedValue([
      { track_id: 1, explicit: false, ai: true },
    ]);
    const store = createTrackFlags();
    store.setShowLabels(false);
    await store.ensure(["tidal:1"]);
    expect(api.getTrackFlags).not.toHaveBeenCalled();
    expect(store.labels(track(1))).toEqual([]);
  });

  it("uses the DTO explicit flag before enrichment lands", () => {
    const store = createTrackFlags();
    expect(store.labels(track(1, true))).toEqual(["explicit"]);
    expect(store.labels(track(2, false))).toEqual([]);
  });
});

describe("init and reset", () => {
  it("keeps the config toggles across reset and clears the flag cache", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({
      content: { block_explicit: true, block_ai: true, show_labels: false },
    } as never);
    const store = createTrackFlags();
    await store.init();
    expect(store.blockExplicit).toBe(true);
    expect(store.blockAi).toBe(true);
    expect(store.showLabels).toBe(false);
    store.reset();
    expect(store.blockExplicit).toBe(true);
    expect(store.blockAi).toBe(true);
    expect(store.showLabels).toBe(false);
    expect(store.isBlocked({ track_id: "tidal:1", explicit: true })).toBe(false);
  });
});
