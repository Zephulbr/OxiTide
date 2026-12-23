import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import cargo from "../../../../Cargo.toml?raw";
import { createCues } from "./cues";
import { FEATURES, WAITING } from "./features";
import { cornerWidth, places, pose, sleeveAt, stackWidth } from "./stack";
import { wire, type Box } from "./wire";

const N = FEATURES.length;
const W = WAITING.length;

describe("the stack", () => {
  it("keeps the sleeve in front where it is when it closes up", () => {
    for (let front = 0; front < N; front += 1) {
      expect(places("rest", front, N, W)[front]).toBeCloseTo(places("open", front, N, W)[front]);
    }
  });

  it("puts the waiting sleeves behind the features, inside the open stack's width", () => {
    const lefts = places("open", 0, N, W);
    expect(lefts).toHaveLength(N + W);
    expect([...lefts].sort((a, b) => a - b)).toEqual(lefts);
    expect(stackWidth(N, W)).toBeCloseTo(lefts[N + W - 1] + 1);
    for (let front = 0; front < N; front += 1) {
      expect(places("rest", front, N, W)[N + W - 1] + 1).toBeLessThanOrEqual(stackWidth(N, W) + 1e-9);
    }
  });

  it("is as wide in the corner as its features' sleeves", () => {
    expect(cornerWidth(1)).toBe(1);
    expect(cornerWidth(N)).toBeCloseTo(places("small", 0, N, W)[N - 1] + 1);
  });

  it("steps down as History's fan does, each side keeping its outer edge", () => {
    expect(pose(1, 1)).toEqual({ depth: 0, scale: 1, brightness: 1, shift: 0 });
    expect(pose(3, 1).scale).toBeCloseTo(0.84);
    expect(pose(3, 1).brightness).toBeCloseTo(0.76);
    expect(pose(3, 1).shift).toBeCloseTo(0.16);
    expect(pose(0, 2).shift).toBe(0);
  });

  it("finds the sleeve under the pointer: the front one whole, the others by what shows", () => {
    const lefts = places("open", 1, N, W);
    expect(sleeveAt(-0.01, lefts, 1)).toBe(-1);
    expect(sleeveAt(0.1, lefts, 1)).toBe(0);
    expect(sleeveAt(lefts[1] + 0.01, lefts, 1)).toBe(1);
    expect(sleeveAt(lefts[1] + 0.99, lefts, 1)).toBe(1);
    expect(sleeveAt(lefts[1] + 1.05, lefts, 1)).toBe(2);
    expect(sleeveAt(lefts[2] + 1.05, lefts, 1)).toBe(3);
    expect(sleeveAt(lefts[5] + 1.01, lefts, 1)).toBe(-1);
  });

  it("a slow sweep brings each sleeve forward once, both ways", () => {
    const sweep = (xs: number[], start: number) => {
      let front = start;
      const seen: number[] = [];
      for (const x of xs) {
        const i = sleeveAt(x, places("open", front, N, W), front);
        if (i < 0 || i >= N || i === front) continue;
        front = i;
        seen.push(i);
      }
      return seen;
    };
    const xs = Array.from({ length: Math.floor(stackWidth(N, W) * 100) }, (_, i) => i / 100);
    const others = Array.from({ length: N - 1 }, (_, i) => i + 1);
    expect(sweep(xs, 0)).toEqual(others);
    expect(sweep([...xs].reverse(), N - 1)).toEqual(others.map((i) => i - 1).reverse());
  });
});

describe("the line", () => {
  const text: Box = { x: 40, y: 200, w: 320, h: 28 };
  /// The arrow's three points; the middle one is its tip.
  const arrow = (d: string) => [...d.matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])]);

  it("ends in an arrow pointing right at a part right of the words", () => {
    const line = wire({ target: { x: 500, y: 400, w: 120, h: 36 }, first: text, last: text, clear: 400 });
    expect(line.path.startsWith("M374 214 ")).toBe(true);
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([499, 418]);
    expect(Math.max(a[0], b[0])).toBeLessThan(tip[0]);
  });

  it("points left at a part left of the words, starting before the first line", () => {
    const words: Box = { x: 330, y: 200, w: 400, h: 28 };
    const line = wire({ target: { x: 210, y: 90, w: 24, h: 24 }, first: words, last: words, clear: 760 });
    expect(line.path.startsWith("M316 214 ")).toBe(true);
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([235, 102]);
    expect(Math.min(a[0], b[0])).toBeGreaterThan(tip[0]);
  });

  it("comes up into the plus from below", () => {
    const words: Box = { x: 330, y: 200, w: 400, h: 28 };
    const line = wire({ target: { x: 180, y: 240, w: 24, h: 24 }, first: words, last: words, clear: 760, arrival: "below" });
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([192, 265]);
    expect(Math.min(a[1], b[1])).toBeGreaterThan(tip[1]);
  });

  it("comes down onto the player bar's chip", () => {
    const line = wire({ target: { x: 600, y: 590, w: 160, h: 32 }, first: text, last: text, clear: 520, arrival: "above" });
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([680, 589]);
    expect(Math.max(a[1], b[1])).toBeLessThan(tip[1]);
  });

  it("drops straight from words that reach over the part", () => {
    const line = wire({ target: { x: 280, y: 400, w: 100, h: 50 }, first: text, last: text, clear: 400, arrival: "above" });
    expect(line.path.startsWith("M330 234 ")).toBe(true);
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([330, 399]);
    expect((a[0] + b[0]) / 2).toBeCloseTo(330);
  });

  it("goes down beside the words to what stands below them", () => {
    const words: Box = { x: 330, y: 200, w: 400, h: 28 };
    const line = wire({ target: { x: 320, y: 420, w: 580, h: 190 }, first: words, last: words, clear: 760, arrival: "under" });
    // Its way down is between the sidebar (248) and the words.
    expect(line.path).toContain("M316 214 Q296 214 296 232 V442");
    const [a, tip, b] = arrow(line.arrow);
    expect(tip).toEqual([319, 484]);
    expect(Math.max(a[0], b[0])).toBeLessThan(tip[0]);
  });

  it("goes round the open menu to the quality badge", () => {
    const line = wire({ target: { x: 745, y: 590, w: 110, h: 30 }, first: text, last: text, clear: 516, menuLeft: 570, arrival: "around" });
    // Its long way down is between the words and the menu.
    expect(line.path).toContain("H527 Q543 214 543 230 V531");
    expect(arrow(line.arrow)[1]).toEqual([744, 605]);
  });

  it("leaves from the last line of a step that wraps", () => {
    const last: Box = { x: 40, y: 230, w: 90, h: 28 };
    const line = wire({ target: { x: 500, y: 400, w: 120, h: 36 }, first: text, last, clear: 400 });
    expect(line.path.startsWith("M144 244 H400")).toBe(true);
  });
});

describe("a step's timers", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("drop what is left when another step starts", () => {
    const cues = createCues(() => false);
    const run = vi.fn();
    cues.after(600, run);
    vi.advanceTimersByTime(500);
    cues.clear();
    vi.advanceTimersByTime(500);
    expect(run).not.toHaveBeenCalled();
  });

  it("do not wait for movement with reduced motion", () => {
    const cues = createCues(() => true);
    const run = vi.fn();
    cues.after(1500, run);
    vi.advanceTimersByTime(60);
    expect(run).toHaveBeenCalledOnce();
  });
});

describe("done with a step", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("comes at once when there was nothing to wait for", () => {
    const done = vi.fn();
    createCues(() => false).whenDone(done);
    expect(done).toHaveBeenCalledOnce();
  });

  it("comes once, after the last timer, also one that another set", () => {
    const cues = createCues(() => false);
    const done = vi.fn();
    cues.after(100, () => cues.after(100, () => {}));
    cues.after(150, () => {});
    cues.whenDone(done);
    vi.advanceTimersByTime(199);
    expect(done).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(done).toHaveBeenCalledOnce();
  });

  it("never comes for a step that was dropped", () => {
    const cues = createCues(() => false);
    const done = vi.fn();
    cues.after(100, () => {});
    cues.whenDone(done);
    cues.clear();
    vi.advanceTimersByTime(500);
    expect(done).not.toHaveBeenCalled();
  });
});

describe("the features", () => {
  // The Tag editor is a blank sleeve for now (owner, 2026-12-23): 2.0 must not ship with it.
  it("have no sleeve waiting for its page in a release", () => {
    const version = /^version = "([^"]+)"/m.exec(cargo)?.[1] ?? "";
    expect(version).toMatch(/^\d+\.\d+\.\d+/);
    if (!version.includes("-")) expect(WAITING).toEqual([]);
  });
});
