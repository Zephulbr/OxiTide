import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type LocalMixShelf, type TrackSummary } from "./api";
import { isMixGone, loadMixRows, mixOrigin, playMix } from "./localMixes";
import { forgetMixOrders, rememberMixOrder } from "./mixOrder";
import type { Toasts } from "./toasts.svelte";
import { clearViewCache, load as loadCached, peek } from "./viewCache";
import { localMixesSource } from "./viewData";

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  api: { localMix: vi.fn(), localMixes: vi.fn(), playTracks: vi.fn(async () => {}), setPlaySource: vi.fn(async () => {}) },
}));

const mix: LocalMixShelf = { id: "decade:1990", kind: "decade", parts: { decade: 1990 }, track_count: 2, covers: [], artists: [] };
const row = (n: number): TrackSummary => ({
  track: `local:t${n}`,
  title: `S${n}`,
  artist: "A",
  duration_secs: 1,
  available: true,
});

beforeEach(() => {
  vi.clearAllMocks();
  clearViewCache();
  forgetMixOrders();
});

describe("local mixes' helpers", () => {
  it("recognises the backend's gone-mix error", () => {
    expect(isMixGone("that mix is not in the library any more")).toBe(true);
    expect(isMixGone("the library is still opening")).toBe(false);
  });

  it("makes the From mix line open the mix's page", () => {
    expect(mixOrigin(mix)).toEqual({ kind: "mix", name: "The 1990s", route: { name: "local-mix", id: "decade:1990" } });
  });

  it("reads every page until the total", async () => {
    vi.mocked(api.localMix).mockImplementation(async (_id, page) =>
      page.offset === 0
        ? { mix, items: { items: [row(1)], total: 2 }, reason: null }
        : { mix, items: { items: [row(2)], total: 2 }, reason: null },
    );
    expect((await loadMixRows("decade:1990")).map((r) => r.track)).toEqual(["local:t1", "local:t2"]);
  });

  it("plays a card in the order chosen on the mix's page, every page of it", async () => {
    vi.mocked(api.localMix).mockImplementation(async (_id, page) => ({
      mix,
      items: { items: [row(page.offset + 1)], total: 2 },
      reason: null,
    }));
    const toasts = { show: vi.fn() } as unknown as Toasts;
    await playMix(mix, toasts);
    expect(vi.mocked(api.localMix).mock.calls).toEqual([
      ["decade:1990", { offset: 0, limit: 200 }],
      ["decade:1990", { offset: 1, limit: 200 }],
    ]);

    vi.mocked(api.localMix).mockClear();
    rememberMixOrder("decade:1990", "flow");
    await playMix(mix, toasts);
    expect(vi.mocked(api.localMix).mock.calls).toEqual([
      ["decade:1990", { offset: 0, limit: 200 }, "flow"],
      ["decade:1990", { offset: 1, limit: 200 }, "flow"],
    ]);

    // Back to the mix's own order: the plain call again.
    vi.mocked(api.localMix).mockClear();
    rememberMixOrder("decade:1990", "mix");
    await playMix(mix, toasts);
    expect(vi.mocked(api.localMix).mock.calls[0]).toHaveLength(2);
  });

  it.each(["similar", "flow"] as const)("never asks another order of a %s mix", async (kind) => {
    const sound: LocalMixShelf = { ...mix, id: `${kind}:x`, kind };
    rememberMixOrder(sound.id, "flow");
    vi.mocked(api.localMix).mockResolvedValue({ mix: sound, items: { items: [row(1)], total: 1 }, reason: null });
    await playMix(sound, { show: vi.fn() } as unknown as Toasts);
    expect(vi.mocked(api.localMix).mock.calls).toEqual([[sound.id, { offset: 0, limit: 200 }]]);
  });

  it("tells the user when the mix is gone, asks the shelves again, and plays nothing", async () => {
    vi.mocked(api.localMixes).mockResolvedValue([mix]);
    await loadCached(localMixesSource(), () => {});
    expect(peek(localMixesSource())).toBeDefined();
    vi.mocked(api.localMix).mockRejectedValue("that mix is not in the library any more");
    const show = vi.fn();
    await playMix(mix, { show } as unknown as Toasts);
    expect(show).toHaveBeenCalledWith(expect.stringContaining("This mix is gone"), { severity: "info" });
    expect(peek(localMixesSource())).toBeUndefined();
    expect(api.playTracks).not.toHaveBeenCalled();
  });
});
