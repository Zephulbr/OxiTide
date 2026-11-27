import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type LocalMixShelf, type TrackSummary } from "./api";
import { isMixGone, loadMixRows, mixOrigin, playMix } from "./localMixes";
import type { Toasts } from "./toasts.svelte";
import { clearViewCache, load as loadCached, peek } from "./viewCache";
import { localMixesSource } from "./viewData";

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  api: { localMix: vi.fn(), localMixes: vi.fn(), playTracks: vi.fn(async () => {}) },
}));

const mix: LocalMixShelf = { id: "decade:1990", kind: "decade", parts: { decade: 1990 }, track_count: 2, covers: [] };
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
