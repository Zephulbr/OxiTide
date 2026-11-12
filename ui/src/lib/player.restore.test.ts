import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  restoreSession: vi.fn(),
  getPlaybackState: vi.fn(),
}));

vi.mock("./api", () => ({ api: mocks }));

import { createPlayer, emptyState } from "./player.svelte";
import type { QueueItem, StreamMeta } from "./api";

const queue: QueueItem[] = [
  { track_id: "tidal:1", title: "A", artist: "X", album: "", duration_secs: 10, cover: null },
  { track_id: "tidal:2", title: "B", artist: "Y", album: "", duration_secs: 10, cover: null },
];

beforeEach(() => {
  mocks.restoreSession.mockReset().mockResolvedValue(undefined);
  mocks.getPlaybackState.mockReset().mockResolvedValue({
    ...emptyState(),
    current: queue[1],
    queue,
    current_index: 1,
  });
});

describe("player.restore", () => {
  it("restores the saved session paused, with shuffle and repeat", async () => {
    const player = createPlayer();
    await player.restore(queue, 1, 1500, true, "all");

    expect(mocks.restoreSession).toHaveBeenCalledWith(queue, 1, 1500, true, "all");
    expect(mocks.getPlaybackState).toHaveBeenCalled();
  });

  it("applies the saved stream meta to the paused snapshot", async () => {
    const stream: StreamMeta = {
      quality: "max",
      codec: "flac",
      sample_rate: 44_100,
      bit_depth: 24,
      channels: 2,
      bitrate_kbps: 1058,
    };
    const player = createPlayer();
    await player.restore(queue, 1, 1500, false, "off", stream);

    expect(player.state.stream).toEqual(stream);
  });

  it("keeps the snapshot stream when none was saved", async () => {
    const player = createPlayer();
    await player.restore(queue, 1, 1500, false, "off");

    expect(player.state.stream).toBeNull();
  });

  it("does nothing for an empty queue", async () => {
    const player = createPlayer();
    await player.restore([], 0, 0, false, "off");

    expect(mocks.restoreSession).not.toHaveBeenCalled();
    expect(mocks.getPlaybackState).not.toHaveBeenCalled();
  });
});
