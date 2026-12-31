import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SleepTimerDto } from "./api";
import { createSleepTimer, endOfTrackDue, SLEEP_FADE_MS } from "./sleepTimer.svelte";

// The timer itself runs in the app: its rules, the queue's end and the fade among them, are tested in `sleep_timer.rs`.

const MINUTE = 60_000;
const OFF: SleepTimerDto = { mode: "off", minutes: null, leftMs: null };
const running = (minutes: number, leftMs = minutes * MINUTE): SleepTimerDto => ({ mode: "duration", minutes, leftMs });
const END: SleepTimerDto = { mode: "endOfTrack", minutes: null, leftMs: null };

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-10-04T12:00:00Z"));
});

afterEach(() => {
  vi.useRealTimers();
});

/// An app whose timer is `now` until it is set. `say` is its event.
async function setup(now: SleepTimerDto = OFF) {
  let app = now;
  let say: (timer: SleepTimerDto) => void = () => {};
  const unlisten = vi.fn();
  const failures: unknown[] = [];
  const set = vi.fn(async (request: { minutes?: number; endOfTrack?: boolean }) => {
    app = request.minutes ? running(request.minutes) : request.endOfTrack ? END : OFF;
    return app;
  });
  const timer = createSleepTimer((error) => failures.push(error), {
    load: async () => app,
    set,
    listen: async (handler) => {
      say = handler;
      return unlisten;
    },
  });
  const stop = timer.start();
  await vi.advanceTimersByTimeAsync(0);
  return { timer, set, failures, unlisten, stop, say: (next: SleepTimerDto) => say(next) };
}

describe("sleep timer", () => {
  it("shows a duration at once and counts it down", async () => {
    const { timer, set } = await setup();
    timer.armMinutes(15);
    expect(timer.mode).toBe("duration");
    expect(timer.totalMinutes).toBe(15);
    expect(timer.remainingMs).toBe(15 * MINUTE);
    expect(set.mock.calls).toEqual([[{ minutes: 15 }]]);

    await vi.advanceTimersByTimeAsync(MINUTE);
    expect(timer.remainingMs).toBe(14 * MINUTE);
    // It waits at zero for the app to say that it is over.
    await vi.advanceTimersByTimeAsync(20 * MINUTE);
    expect(timer.remainingMs).toBe(0);
    expect(timer.mode).toBe("duration");
  });

  it("is off when the app says so", async () => {
    const { timer, say } = await setup();
    timer.armMinutes(1);
    await vi.advanceTimersByTimeAsync(MINUTE);
    say(OFF);
    expect(timer.mode).toBe("off");
    expect(timer.totalMinutes).toBeNull();
    expect(timer.remainingMs).toBeNull();
  });

  it("shows a timer that runs already, after the page was loaded again", async () => {
    const { timer } = await setup(running(30, 12 * MINUTE));
    expect(timer.mode).toBe("duration");
    expect(timer.totalMinutes).toBe(30);
    expect(timer.remainingMs).toBe(12 * MINUTE);
  });

  it("follows what a phone sets", async () => {
    const { timer, say, set } = await setup();
    say(running(45));
    expect(timer.totalMinutes).toBe(45);
    say(END);
    expect(timer.mode).toBe("end-of-track");
    expect(set).not.toHaveBeenCalled();
  });

  it("keeps what it heard over an answer that is older", async () => {
    const { timer, say, set } = await setup();
    set.mockImplementationOnce(async () => {
      await new Promise((done) => setTimeout(done, 200));
      return running(15);
    });
    timer.armMinutes(15);
    say(running(60));
    await vi.advanceTimersByTimeAsync(300);
    expect(timer.totalMinutes).toBe(60);
  });

  it("cancel turns it off", async () => {
    const { timer, set } = await setup(running(30));
    timer.cancel();
    expect(timer.mode).toBe("off");
    expect(set.mock.calls).toEqual([[{}]]);
  });

  it("goes off again when the app refuses to run it, as over an empty queue", async () => {
    const { timer, set } = await setup();
    set.mockResolvedValueOnce(OFF);
    timer.armMinutes(30);
    await vi.advanceTimersByTimeAsync(0);
    expect(timer.mode).toBe("off");
  });

  it("says why it could not be set, and shows what the app has", async () => {
    const { timer, set, failures } = await setup(running(30, 10 * MINUTE));
    set.mockRejectedValueOnce("playback is not ready");
    timer.armEndOfTrack();
    await vi.advanceTimersByTimeAsync(0);
    expect(failures).toEqual(["playback is not ready"]);
    expect(timer.mode).toBe("duration");
    expect(timer.remainingMs).toBe(10 * MINUTE);
  });

  it("ignores non-positive custom durations", async () => {
    const { timer, set } = await setup();
    timer.armMinutes(0);
    timer.armMinutes(-5);
    timer.armMinutes(Number.NaN);
    expect(timer.mode).toBe("off");
    expect(set).not.toHaveBeenCalled();
  });

  it("re-arming replaces the previous duration", async () => {
    const { timer } = await setup();
    timer.armMinutes(60);
    await vi.advanceTimersByTimeAsync(10_000);
    timer.armMinutes(15);
    await vi.advanceTimersByTimeAsync(0);
    expect(timer.totalMinutes).toBe(15);
    expect(timer.remainingMs).toBe(15 * MINUTE);
  });

  it("end-of-track reports no countdown", async () => {
    const { timer, set } = await setup();
    timer.armEndOfTrack();
    expect(timer.mode).toBe("end-of-track");
    expect(timer.remainingMs).toBeNull();
    expect(timer.totalMinutes).toBeNull();
    expect(set.mock.calls).toEqual([[{ endOfTrack: true }]]);
  });

  it("stops listening and counting with the page", async () => {
    const { timer, stop, unlisten } = await setup();
    timer.armMinutes(15);
    await vi.advanceTimersByTimeAsync(0);
    stop();
    expect(unlisten).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("endOfTrackDue (an update set to install after this track)", () => {
  it("is due once the fade is all that is left", () => {
    expect(endOfTrackDue(200_000 - SLEEP_FADE_MS - 1, 200_000)).toBe(false);
    expect(endOfTrackDue(200_000 - SLEEP_FADE_MS, 200_000)).toBe(true);
    expect(endOfTrackDue(199_999, 200_000)).toBe(true);
  });

  it("starts a crossfade's length earlier", () => {
    expect(endOfTrackDue(200_000 - SLEEP_FADE_MS - 3_000, 200_000, 3_000)).toBe(true);
    expect(endOfTrackDue(200_000 - SLEEP_FADE_MS - 3_001, 200_000, 3_000)).toBe(false);
    // A negative lead counts as none.
    expect(endOfTrackDue(200_000 - SLEEP_FADE_MS, 200_000, -500)).toBe(true);
  });

  it("is never due without a duration or past the end", () => {
    expect(endOfTrackDue(0, 0)).toBe(false);
    expect(endOfTrackDue(200_000, 200_000)).toBe(false);
  });
});
