import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(async () => null) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import {
  applyEvent,
  createPlayer,
  reduce,
  emptyState,
  reconcileSeek,
  muteTarget,
  shownVolume,
  volumeIcon,
  SEEK_HOLD_MS,
  type PendingSeek,
  type PlayerState,
} from "./player.svelte";

describe("player reducer", () => {
  it("applies a state event", () => {
    const next = reduce(emptyState(), {
      type: "state", playing: true, buffering: false, current: null,
      position_ms: 0, duration_ms: 0, volume: 0.5, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
      dsp_active: false, dsp_stages: [], crossfade_ms: 0,
      queue_rev: 0, queue: [],
      stream: null,
    });
    expect(next.playing).toBe(true);
    expect(next.volume).toBe(0.5);
  });

  it("mirrors the stream metadata", () => {
    const next = reduce(emptyState(), {
      type: "state", playing: true, buffering: false, current: null,
      position_ms: 0, duration_ms: 0, volume: 1, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
      dsp_active: false, dsp_stages: [], crossfade_ms: 0,
      queue_rev: 0, queue: [],
      stream: { quality: "lossless", codec: "flac", sample_rate: 44100, bit_depth: 16, channels: 2, bitrate_kbps: 1000 },
    });
    expect(next.stream?.sample_rate).toBe(44100);
  });

  it("applies a position event without clobbering the queue", () => {
    const start: PlayerState = { ...emptyState(), queue: [
      { track_id: "tidal:1", title: "T", artist: "A", album: "", duration_secs: 10, cover: null },
    ] };
    const next = reduce(start, { type: "position", position_ms: 1000, duration_ms: 10000, lead_ms: 0 });
    expect(next.position_ms).toBe(1000);
    expect(next.queue).toHaveLength(1);
  });

  it("captures errors", () => {
    const next = reduce(emptyState(), { type: "error", code: "auth", message: "nope" });
    expect(next.error).toBe("nope");
  });
});

describe("mute target", () => {
  it("silences when the current volume is audible", () => {
    expect(muteTarget(0.7, 0.7)).toBe(0);
  });

  it("restores the last audible volume when muted", () => {
    expect(muteTarget(0, 0.7)).toBe(0.7);
  });

  it("falls back to half volume when there is no audible history", () => {
    expect(muteTarget(0, 0)).toBe(0.5);
  });
});

describe("shown volume", () => {
  it("is the slider unless exclusive mode fixes the volume at 100%", () => {
    expect(shownVolume({ volume: 0.42, volume_fixed: false })).toBe(0.42);
    expect(shownVolume({ volume: 0.42, volume_fixed: true })).toBe(1);
  });
});

describe("volume icon", () => {
  it("shows the crossed speaker when muted", () => {
    expect(volumeIcon(0)).toBe("volume-x");
  });

  it("shows one wave below the split", () => {
    expect(volumeIcon(0.01)).toBe("volume-1");
    expect(volumeIcon(0.49)).toBe("volume-1");
  });

  it("shows two waves at and above the split", () => {
    expect(volumeIcon(0.5)).toBe("volume-2");
    expect(volumeIcon(1)).toBe("volume-2");
  });
});

describe("seek reconciliation", () => {
  const T0 = 1_000_000;
  const pin = (target: number, from: number): PendingSeek => ({ target, from, at: T0 });
  const at = (position_ms: number) => ({ type: "position" as const, position_ms, duration_ms: 600_000, lead_ms: 0 });
  /// The pin after a report `ms` after the seek.
  const after = (pending: PendingSeek, position: number, ms = 300) => reconcileSeek(pending, at(position), T0 + ms);

  it("releases the pending position when the engine catches up", () => {
    const pending = pin(1000, 0);
    expect(after(pending, 100)).toBe(pending);
    expect(after(pending, 1100)).toBeNull();
  });

  it("clears the pending position on errors and track changes", () => {
    expect(reconcileSeek(pin(1000, 0), { type: "error", code: "x", message: "y" }, T0)).toBeNull();
    expect(reconcileSeek(pin(1000, 0), { type: "now_playing", item: null }, T0)).toBeNull();
  });

  // T68: a cast device reports about once a second; its first report after a seek is
  // often already 1–2 s past the target, and the pin held 13:01 for minutes.
  it.each([
    ["forward", 781_000, 120_000],
    ["backward", 60_000, 300_000],
    ["backward by a little", 60_000, 62_500],
  ])("releases on a cast report 1–2 s past a %s seek's target", (_, target, from) => {
    const pending = pin(target, from);
    expect(after(pending, target + 1200, 1100)).toBeNull();
    expect(after(pending, target + 2000, 1900)).toBeNull();
  });

  it("keeps the pin through a report from before a forward seek", () => {
    expect(after(pin(60_000, 10_000), 10_400)).not.toBeNull();
    // A small step forward: the old position is still more than the near window short.
    expect(after(pin(12_000, 10_000), 10_500)).not.toBeNull();
  });

  it("keeps the pin through a report from before a backward seek", () => {
    // Back from 5:00 to 1:00, and back two seconds: the stale report sits at or past the start.
    expect(after(pin(60_000, 300_000), 300_400)).not.toBeNull();
    expect(after(pin(58_000, 60_000), 60_400)).not.toBeNull();
    // A step back inside the near window cannot be told apart, and a jump would not show.
    expect(after(pin(59_700, 60_000), 60_100)).toBeNull();
  });

  it("keeps the pin through a report far past the target", () => {
    expect(after(pin(60_000, 10_000), 60_000 + 3500)).not.toBeNull();
  });

  it("lets the pin go once the hold is over, however the reports land", () => {
    const pending = pin(60_000, 10_000);
    expect(after(pending, 10_400, SEEK_HOLD_MS - 1)).toBe(pending);
    expect(after(pending, 10_400, SEEK_HOLD_MS)).toBeNull();
  });

  it("keeps the pin through the optimistic state event a seek emits", () => {
    expect(
      reconcileSeek(pin(1000, 0), {
        type: "state", playing: true, buffering: false, current: null,
        position_ms: 1000, duration_ms: 2000, volume: 1, shuffle: false,
        repeat: "off", preferred_quality: "lossless",
        output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
        dsp_active: false, dsp_stages: [], crossfade_ms: 0,
        queue_rev: 0, queue: [], stream: null,
      }, T0),
    ).toEqual(pin(1000, 0));
  });
});

describe("the player's seek pin", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  it("pins the slider to the target, and lets go after the hold with no report", async () => {
    vi.useFakeTimers();
    const player = createPlayer();
    await player.seek(42_400.4);
    expect(mocks.invoke).toHaveBeenCalledWith("seek", { positionMs: 42_400 });
    expect(player.pendingSeek).toBe(42_400);
    vi.advanceTimersByTime(SEEK_HOLD_MS - 1);
    expect(player.pendingSeek).toBe(42_400);
    vi.advanceTimersByTime(1);
    expect(player.pendingSeek).toBeNull();
  });
});

describe("player event application", () => {
  const positioned: PlayerState = { ...emptyState(), queue: [
    { track_id: "tidal:1", title: "T", artist: "A", album: "", duration_secs: 10, cover: null },
  ] };

  it("mutates the existing state for a position event", () => {
    const state = { ...positioned };
    const result = applyEvent(state, { type: "position", position_ms: 1000, duration_ms: 10000, lead_ms: 0 });
    expect(result).toBe(state);
    expect(state.position_ms).toBe(1000);
    expect(state.duration_ms).toBe(10000);
    expect(state.queue).toHaveLength(1);
  });

  it("applies a state event field by field", () => {
    const state = { ...positioned, error: "stale" };
    const result = applyEvent(state, {
      type: "state", playing: true, buffering: false, current: null,
      position_ms: 0, duration_ms: 0, volume: 0.5, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
      dsp_active: false, dsp_stages: [], crossfade_ms: 0,
      queue_rev: 0, queue: [],
      stream: null,
    });
    expect(result).toBe(state);
    expect(state.playing).toBe(true);
    expect(state.volume).toBe(0.5);
    expect(state.queue).toEqual([]);
    expect(state.error).toBe("stale");
  });

  it("keeps its queue when a state event omits it", () => {
    const state = { ...positioned, queue_rev: 3 };
    const queue = state.queue;
    applyEvent(state, {
      type: "state", playing: false, buffering: false, current: null,
      position_ms: 0, duration_ms: 0, volume: 0.2, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, dsp_active: false, dsp_stages: [],
      crossfade_ms: 0, queue_rev: 3,
    });
    expect(state.queue).toBe(queue);
    expect(state.volume).toBe(0.2);
    applyEvent(state, {
      type: "state", playing: false, buffering: false, current: null,
      position_ms: 0, duration_ms: 0, volume: 0.2, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, dsp_active: false, dsp_stages: [],
      crossfade_ms: 0, queue_rev: 4, queue: [],
    });
    expect(state.queue).toEqual([]);
    expect(state.queue_rev).toBe(4);
  });

  it("clears the error on now_playing and captures it on error", () => {
    const state = { ...positioned, error: "old", error_code: "output" };
    applyEvent(state, { type: "now_playing", item: null });
    expect(state.error).toBe("");
    expect(state.error_code).toBe("");
    applyEvent(state, { type: "error", code: "auth", message: "nope" });
    expect(state.error).toBe("nope");
    expect(state.error_code).toBe("auth");
  });

  it("keeps queue and position updates when events interleave", () => {
    const state = emptyState();
    applyEvent(state, { type: "position", position_ms: 1000, duration_ms: 10000, lead_ms: 0 });
    applyEvent(state, {
      type: "state", playing: true, buffering: false, current: null,
      position_ms: 1000, duration_ms: 10000, volume: 1, shuffle: false,
      repeat: "off", preferred_quality: "lossless",
      output_mode: "shared", bit_perfect: false, bit_perfect_notice: null,
      dsp_active: false, dsp_stages: [], crossfade_ms: 0,
      queue_rev: 0, queue: [{ track_id: "tidal:1", title: "T", artist: "A", album: "", duration_secs: 10, cover: null }],
      stream: null,
    });
    applyEvent(state, { type: "position", position_ms: 2000, duration_ms: 10000, lead_ms: 0 });
    expect(state.queue).toHaveLength(1);
    expect(state.position_ms).toBe(2000);
  });
});
