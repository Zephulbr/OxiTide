// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { bezier, GLIDE, Glide, OUT, Shell } from "./shell";

/// Frames by hand: 10 ms each.
let frames: Map<number, FrameRequestCallback>;
let now = 0;
let id = 0;
const run = (ms: number) => {
  for (const end = now + ms; now < end; ) {
    now += 10;
    vi.advanceTimersByTime(10);
    const due = [...frames.values()];
    frames.clear();
    for (const frame of due) frame(now);
  }
};
let still = false;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  frames = new Map();
  now = 1000;
  still = false;
  vi.stubGlobal("requestAnimationFrame", (frame: FrameRequestCallback) => {
    frames.set((id += 1), frame);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (which: number) => frames.delete(which));
  vi.stubGlobal("matchMedia", () => ({ matches: still }));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("easing", () => {
  it("starts at 0, ends at 1 and never turns back", () => {
    for (const ease of [GLIDE, OUT, bezier(0.4, 0, 0.2, 1)]) {
      expect(ease(0)).toBeCloseTo(0, 5);
      expect(ease(1)).toBeCloseTo(1, 5);
      let last = 0;
      for (let u = 0; u <= 1; u += 0.05) {
        expect(ease(u)).toBeGreaterThanOrEqual(last - 1e-6);
        last = ease(u);
      }
    }
  });
});

describe("a number that moves", () => {
  it("goes there in its time and says when it has come", () => {
    const paint = vi.fn();
    const done = vi.fn();
    const glide = new Glide(0, paint);
    glide.to(1, 200, OUT, done);
    run(100);
    expect(glide.at).toBeGreaterThan(0.3);
    expect(done).not.toHaveBeenCalled();
    run(150);
    expect([glide.at, glide.moving]).toEqual([1, false]);
    expect(done).toHaveBeenCalledTimes(1);
    expect(paint).toHaveBeenCalled();
  });

  it("stops for a finger, and then nobody is told it has come", () => {
    const done = vi.fn();
    const glide = new Glide(0, () => {});
    glide.to(1, 200, OUT, done);
    run(100);
    glide.set(0.4);
    run(300);
    expect(glide.at).toBe(0.4);
    expect(done).not.toHaveBeenCalled();
  });

  it("follows a goal that moves on", () => {
    const glide = new Glide(0, () => {});
    glide.chase(0.5);
    run(50);
    const half = glide.at;
    expect(half).toBeGreaterThan(0);
    expect(half).toBeLessThan(0.5);
    glide.chase(1);
    run(800);
    expect([glide.at, glide.moving]).toEqual([1, false]);
  });

  it("is there at once with reduced motion", () => {
    still = true;
    const done = vi.fn();
    const glide = new Glide(0, () => {});
    glide.to(1, 400, OUT, done);
    expect([glide.at, done.mock.calls.length]).toEqual([1, 1]);
    glide.chase(0);
    expect(glide.at).toBe(0);
  });
});

describe("the bottom while the page scrolls", () => {
  const shell = () => {
    const made = new Shell();
    made.empty = false;
    made.arrived(0);
    return made;
  };
  const LONG = 5000;

  it("goes away with the scroll and stays away", () => {
    const at = shell();
    for (let y = 20; y <= 300; y += 20) at.scrolled(y, LONG);
    run(800);
    expect([at.away.at, at.lone]).toEqual([1, true]);
  });

  it("settles by itself when the scrolling stops half way", () => {
    const at = shell();
    at.scrolled(20, LONG);
    at.scrolled(60, LONG);
    run(100);
    expect(at.away.goal).toBeCloseTo(0.5, 5);
    run(900);
    expect(at.away.at).toBe(1);
    at.scrolled(20, LONG);
    run(900);
    expect(at.away.at).toBe(0);
  });

  it("waits for the finger before it settles", () => {
    const at = shell();
    at.touch(true);
    at.scrolled(60, LONG);
    run(900);
    expect(at.away.at).toBeCloseTo(0.5, 2);
    at.touch(false);
    run(900);
    expect(at.away.at).toBe(1);
  });

  it("is all there on another page, and on a short one", () => {
    const at = shell();
    at.scrolled(500, LONG);
    run(800);
    at.arrived(3000);
    run(800);
    expect(at.away.at).toBe(0);
    at.scrolled(3000, LONG);
    expect(at.away.goal).toBe(0);
    at.scrolled(3500, LONG);
    expect(at.away.goal).toBe(1);
    at.scrolled(100, 130);
    expect(at.away.goal).toBe(0);
  });

  it("stays away at the end of a page, and comes back once it is scrolled up", () => {
    const at = shell();
    at.scrolled(4700, LONG);
    at.scrolled(LONG, LONG);
    run(800);
    expect(at.away.at).toBe(1);
    // Past the end and back, as Safari's pages go.
    for (const y of [LONG + 60, LONG + 90, LONG + 30, LONG]) at.scrolled(y, LONG);
    run(800);
    expect(at.away.at).toBe(1);
    at.scrolled(LONG - 50, LONG);
    run(800);
    expect(at.away.at).toBe(0);
  });

  it("does not take it for scrolling up when the end comes to meet the page", () => {
    const at = shell();
    at.scrolled(LONG, LONG);
    run(800);
    // The address bar goes: the screen is 56 higher, and the page that much less to scroll.
    at.scrolled(LONG - 56, LONG - 56);
    run(800);
    expect(at.away.at).toBe(1);
    at.scrolled(LONG - 106, LONG - 56);
    run(800);
    expect(at.away.at).toBe(0);
  });

  it("does not move while someone types, the player is open or nothing plays", () => {
    const at = shell();
    at.typing = true;
    at.scrolled(500, LONG);
    expect(at.away.goal).toBe(0);
    at.typing = false;
    at.player.set(1);
    at.scrolled(900, LONG);
    expect(at.away.goal).toBe(0);
    at.player.set(0);
    at.empty = true;
    at.scrolled(1200, LONG);
    at.hide(1);
    expect(at.away.goal).toBe(0);
  });

  it("comes back with a pull on the cover that stays", () => {
    const at = shell();
    at.hide(1);
    run(800);
    at.pull(23);
    expect(at.away.at).toBeCloseTo(0.5, 5);
    at.pull(60);
    expect(at.away.at).toBe(0);
  });

  it("tells whoever draws, until they stop listening", () => {
    const at = shell();
    const paint = vi.fn();
    const stop = at.watch(paint);
    expect(paint).toHaveBeenCalledTimes(1);
    at.tab.set(1);
    at.resize({ width: 385, height: 734, base: 734 });
    expect(paint).toHaveBeenCalledTimes(3);
    stop();
    at.tab.set(2);
    expect(paint).toHaveBeenCalledTimes(3);
  });
});
