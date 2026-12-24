// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";

/// `frameDue` reads the platform tag once, at import, and keeps its gate in
/// module state; each test gets a fresh copy.
async function load(platform?: string) {
  vi.resetModules();
  if (platform) document.documentElement.dataset.platform = platform;
  return (await import("./frameGate")).frameDue;
}

async function loadSpin(platform?: string) {
  vi.resetModules();
  if (platform) document.documentElement.dataset.platform = platform;
  return (await import("./frameGate")).gatedSpin;
}

/// A manual rAF: `run(t)` fires the callbacks queued for the frame at `t`.
function fakeFrames() {
  let queued: FrameRequestCallback[] = [];
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => queued.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {
    queued = [];
  });
  return {
    run(t: number) {
      const due = queued;
      queued = [];
      due.forEach((cb) => cb(t));
    },
  };
}

describe("frameGate", () => {
  afterEach(() => {
    delete document.documentElement.dataset.platform;
    vi.unstubAllGlobals();
  });

  it("keeps each loop's own step off Linux", async () => {
    const frameDue = await load();
    expect(frameDue(16)).toBe(true);
    expect(frameDue(17)).toBe(true);
    expect(frameDue(100, null, 15)).toBe(true);
    expect(frameDue(110, 100, 15)).toBe(false);
    expect(frameDue(116, 100, 15)).toBe(true);
  });

  it("draws every other 60 Hz frame on Linux, with whole-ms frame times", async () => {
    const frameDue = await load("linux");
    const times = [1000, 1016, 1033, 1049, 1066, 1083, 1099, 1116];
    expect(times.map((t) => frameDue(t))).toEqual([true, false, true, false, true, false, true, false]);
  });

  it("opens one shared gate for every loop in a frame on Linux", async () => {
    const frameDue = await load("linux");
    // Two loops that started a frame apart still draw on the same frames.
    expect([frameDue(1000), frameDue(1000, 990)]).toEqual([true, true]);
    expect([frameDue(1016, 1000), frameDue(1016, null)]).toEqual([false, false]);
    expect([frameDue(1033, 1000), frameDue(1033, 1000, 1000 / 30 - 1)]).toEqual([true, true]);
  });

  /// How many of the frames a monitor of `hz` shows from `from` on are drawn, per
  /// second, with rAF times rounded to whole ms as WebKit does.
  function drawn(frameDue: (t: number) => boolean, hz: number, from: number, frames: number) {
    let count = 0;
    for (let i = 0; i < frames; i++) {
      if (frameDue(Math.round(from + (i * 1000) / hz))) count += 1;
    }
    return (count * hz) / frames;
  }

  it("draws evenly near 60 fps on a fast monitor on Linux", async () => {
    for (const [hz, fps] of [[120, 60], [144, 48], [165, 55], [240, 60]]) {
      const frameDue = await load("linux");
      drawn(frameDue, hz, 1000, 24);
      const from = 1000 + (24 * 1000) / hz;
      const due = Array.from({ length: 600 }, (_, i) => i).filter((i) => frameDue(Math.round(from + (i * 1000) / hz)));
      const gaps = new Set(due.slice(1).map((at, i) => at - due[i]));
      expect([...gaps], `${hz} Hz`).toEqual([hz / fps]);
    }
  });

  it("keeps 30 fps at 60 and 75 Hz, and after moving to such a monitor", async () => {
    for (const [hz, fps] of [[60, 30], [75, 25]]) {
      expect(Math.abs(drawn(await load("linux"), hz, 1000, 600) - fps), `${hz} Hz`).toBeLessThan(2);
    }
    const frameDue = await load("linux");
    drawn(frameDue, 165, 1000, 330);
    drawn(frameDue, 60, 3010, 60);
    expect(drawn(frameDue, 60, 4010, 600)).toBeCloseTo(30, 0);
  });

  it("does not change pace for a few late frames", async () => {
    const frameDue = await load("linux");
    drawn(frameDue, 165, 1000, 165);
    drawn(frameDue, 60, 2000, 12);
    expect(drawn(frameDue, 165, 2200, 30)).toBeGreaterThan(48);
  });

  it("leaves the spin to CSS off Linux", async () => {
    const gatedSpin = await loadSpin();
    const frames = fakeFrames();
    const node = document.createElement("span");
    gatedSpin(node, { spinning: true, turnMs: 1800 });
    frames.run(1000);
    frames.run(1033);
    expect(node.style.transform).toBe("");
  });

  it("turns on the gate's frames on Linux and returns to 0 when stopped", async () => {
    const gatedSpin = await loadSpin("linux");
    const frames = fakeFrames();
    const node = document.createElement("span");
    const action = gatedSpin(node, { spinning: true, turnMs: 1800 });
    frames.run(1000);
    expect(node.style.transform).toBe("rotate(0deg)");
    frames.run(1016);
    expect(node.style.transform).toBe("rotate(0deg)");
    frames.run(1450);
    expect(node.style.transform).toBe("rotate(90deg)");
    action.update?.({ spinning: false, turnMs: 1800 });
    expect(node.style.transform).toBe("");
  });
});
