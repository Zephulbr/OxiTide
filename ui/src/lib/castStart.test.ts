import { describe, expect, it } from "vitest";
import type { PlaybackState } from "./api";
import { createCastStart } from "./castStart.svelte";
import { queueItem } from "./test/fakes";

const CAST = { device_id: "txt-den", device_name: "Den" };
type Watched = Pick<PlaybackState, "cast" | "current" | "playing" | "buffering">;
const state = (over: Partial<Watched> = {}): Watched => ({
  cast: CAST,
  current: queueItem(1),
  playing: true,
  buffering: true,
  ...over,
});

describe("the player's waiting line", () => {
  it("is the PC's network line while not casting, and nothing while nothing waits", () => {
    const start = createCastStart();
    expect(start.line(state({ cast: undefined }))).toBe("waiting for network…");
    expect(start.line(state({ buffering: false }))).toBeNull();
  });

  it("says the device is starting until it is heard playing the track", () => {
    const start = createCastStart();
    start.observe(state());
    expect(start.line(state())).toBe("Starting on Den…");
    // Heard playing: a later wait on the same track is the device buffering (a seek, a stall).
    start.observe(state({ buffering: false }));
    start.observe(state());
    expect(start.line(state())).toBe("Buffering on Den…");
  });

  it("starts again for the next track and for another device", () => {
    const start = createCastStart();
    start.observe(state({ buffering: false }));
    expect(start.line(state({ current: queueItem(2) }))).toBe("Starting on Den…");
    const kitchen = { device_id: "txt-kitchen", device_name: "Kitchen" };
    expect(start.line(state({ cast: kitchen }))).toBe("Starting on Kitchen…");
  });

  it("forgets the device once the cast ends", () => {
    const start = createCastStart();
    start.observe(state({ buffering: false }));
    start.observe(state({ cast: undefined, buffering: false }));
    expect(start.line(state())).toBe("Starting on Den…");
  });

  it("does not count a paused device as heard", () => {
    const start = createCastStart();
    start.observe(state({ playing: false, buffering: false }));
    expect(start.line(state())).toBe("Starting on Den…");
  });
});
