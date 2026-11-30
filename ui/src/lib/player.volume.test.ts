import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  setVolume: vi.fn(),
}));

vi.mock("./api", () => ({ api: mocks }));

import { createPlayer } from "./player.svelte";

describe("player volume while fixed (ASIO)", () => {
  it("sends nothing to the backend, mute included", async () => {
    mocks.setVolume.mockReset().mockResolvedValue(undefined);
    const player = createPlayer();
    player.state.volume = 1;
    player.state.volume_fixed = true;

    await player.setVolume(0.3, true);
    await player.setVolume(0.2, true, true);
    await player.toggleMute();

    expect(mocks.setVolume).not.toHaveBeenCalled();
  });

  it("persists normally once the device has a volume again", async () => {
    mocks.setVolume.mockReset().mockResolvedValue(undefined);
    const player = createPlayer();
    player.state.volume_fixed = false;

    await player.setVolume(0.3, true);

    expect(mocks.setVolume).toHaveBeenCalledWith(0.3, true);
  });

  it("a release sends its level once, with nothing pending after it", async () => {
    vi.useFakeTimers();
    try {
      mocks.setVolume.mockReset().mockResolvedValue(undefined);
      const player = createPlayer();
      player.state.volume_fixed = false;

      void player.setVolume(0.4); // a drag frame still pending
      await player.setVolume(0.52, true); // the release
      vi.advanceTimersByTime(100);

      expect(mocks.setVolume.mock.calls).toEqual([[0.52, true]]);
    } finally {
      vi.useRealTimers();
    }
  });
});
