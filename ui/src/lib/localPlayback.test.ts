import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TrackRow } from "./rows";

const api = vi.hoisted(() => ({
  playTracks: vi.fn(async () => {}),
  setPlaySource: vi.fn(async () => {}),
}));
vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  api: new Proxy(api as Record<string, unknown>, {
    get: (target, name: string) => (name in target ? target[name] : async () => []),
  }),
}));

import { playLocalRows } from "./localPlayback";
import { playSource } from "./playSource.svelte";
import { trackFlags } from "./trackFlags.svelte";

function row(n: number, patch: Partial<TrackRow> = {}): TrackRow {
  return {
    track: `local:t${n}`,
    title: `Song ${n}`,
    artist: "Band",
    duration_secs: 100,
    available: true,
    ...patch,
  };
}

function toasts() {
  return { show: vi.fn() } as unknown as Parameters<typeof playLocalRows>[3] & { show: ReturnType<typeof vi.fn> };
}

/// `playLocalRows` hands the work to a promise; one macrotask lets it finish.
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  api.playTracks.mockClear();
  trackFlags.setContentFlags(false, false);
  trackFlags.reset();
});

afterEach(() => {
  trackFlags.setContentFlags(false, false);
  playSource.set(null, []);
});

describe("playing a Local list", () => {
  it("plays every available row from the start row, as a Local list always did", async () => {
    const rows = [row(1), row(2, { available: false }), row(3)];
    playLocalRows(null, rows, 0, toasts());
    await settle();
    expect(api.playTracks).toHaveBeenCalledTimes(1);
    const [items, start, shuffle] = api.playTracks.mock.calls[0] as unknown as [{ track_id: string }[], number, boolean];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect([start, shuffle]).toEqual([0, false]);
  });

  it("leaves out an explicit file while Block explicit is on, and keeps the start on its row", async () => {
    trackFlags.setContentFlags(true, false);
    const rows = [row(1), row(2, { explicit: true }), row(3)];
    playLocalRows(null, rows, 2, toasts());
    await settle();
    const [items, start] = api.playTracks.mock.calls[0] as unknown as [{ track_id: string }[], number];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start).toBe(1);
  });

  it("plays an explicit file when the filter is off", async () => {
    playLocalRows(null, [row(1, { explicit: true })], 0, toasts());
    await settle();
    expect(api.playTracks).toHaveBeenCalledTimes(1);
  });

  it("says so, and plays nothing, when the filter hides every row", async () => {
    trackFlags.setContentFlags(true, false);
    const notice = toasts();
    playLocalRows(null, [row(1, { explicit: true }), row(2, { explicit: true })], 0, notice);
    await settle();
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(notice.show).toHaveBeenCalledTimes(1);
  });

  it("says so when no row can play because every drive is away", async () => {
    const notice = toasts();
    playLocalRows(null, [row(1, { available: false })], 0, notice);
    await settle();
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(notice.show).toHaveBeenCalledTimes(1);
  });
});
