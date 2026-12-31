import { describe, expect, it } from "vitest";
import {
  bottom,
  coverAt,
  edgePath,
  EDGE,
  glowFor,
  keysAt,
  LONE,
  playerFrame,
  RIM,
  ringPath,
  searchAt,
  tug,
  type CoverMoves,
} from "./dock";

/// The measures of the spec's §5, at the widths the page is checked at.
const WIDTHS = [320, 360, 385, 412];

describe("Explore's search bar", () => {
  it.each(WIDTHS)("is 52 high, 10 over the small player and as wide as it, at %i px", (width) => {
    const bar = searchAt(width, 0, false);
    const player = bottom(width, { away: 0 });
    expect([bar.x, bar.width, bar.height, bar.tight]).toEqual([10, width - 20, 52, 0]);
    expect(player.cover.y - (bar.y + bar.height)).toBe(10);
  });

  it.each(WIDTHS)("lies beside the cover that stays, as high as it, at %i px", (width) => {
    const bar = searchAt(width, 1, false);
    const lone = bottom(width, { away: 1 });
    expect([bar.y, bar.height, bar.tight]).toEqual([lone.cover.y, lone.cover.size, 1]);
    expect(lone.glass.x - (bar.x + bar.width)).toBeCloseTo(10, 6);
    expect(bar.full).toBe(width - 20);
  });

  it("has the whole width, right over the tabs, when nothing plays", () => {
    const over = searchAt(384, 0, true);
    expect([over.width, over.y + over.height]).toEqual([364, -80]);
    const typing = searchAt(384, 1, true);
    expect([typing.width, typing.y + typing.height]).toEqual([364, -10]);
  });
});

describe("a page's own keys", () => {
  it.each(WIDTHS)("lie where the search bar does, at its right end, at %i px", (width) => {
    for (const away of [0, 0.5, 1]) {
      const bar = searchAt(width, away, false);
      const keys = keysAt(width, away, false, 190, 0);
      expect(keys.width).toBe(190);
      expect(keys.x + keys.width).toBeCloseTo(bar.x + bar.width);
      expect([keys.y, keys.height]).toEqual([bar.y, bar.height]);
      // Their search takes all of it.
      expect(keysAt(width, away, false, 190, 1)).toMatchObject({ x: bar.x, width: bar.width });
    }
  });

  it("are never wider than there is room", () => {
    const { width } = searchAt(320, 1, false);
    expect(keysAt(320, 1, false, 400, 0).width).toBe(width);
  });
});

describe("the bottom", () => {
  it.each(WIDTHS)("is a cover of 76 with glass of its height, 10 from the sides, at %i px", (width) => {
    const at = bottom(width, { away: 0 });
    expect(at.cover).toMatchObject({ size: 76, y: -156, radius: 14 });
    expect(at.glass).toMatchObject({ y: -156, height: 76, radius: 14 });
    expect(at.glass.x + at.glass.width).toBe(width - 10);
    // The cover sits half a hair over the glass's edge, so no light shows between them.
    expect([at.glass.x, at.cover.x]).toEqual([11, 10]);
    expect([at.sunk, at.lone]).toEqual([0, 0]);
  });

  it.each(WIDTHS)("ends as a cover of 56 in a rim of 5, 10 from the bottom and clear of the phone's Back, at %i px", (width) => {
    const at = bottom(width, { away: 1 });
    const { x, y, width: across, height, radius } = at.glass;
    expect([across, height, radius]).toEqual([66, 66, 33]);
    expect(y + height).toBe(-10);
    expect(width - at.cover.x - at.cover.size).toBeCloseTo(EDGE, 6);
    expect(width - x - across).toBeCloseTo(EDGE - RIM, 6);
    expect(at.cover.size).toBe(LONE);
    expect([at.cover.x - x, at.cover.y - y]).toEqual([RIM, RIM]);
    expect(at.cover.radius).toBe(28);
    expect([at.sunk, at.lone]).toEqual([1, 1]);
  });

  it("keeps a sleeve square", () => {
    const at = bottom(385, { away: 1, square: 1 });
    expect(at.cover.radius).toBeCloseTo(10.3, 1);
    expect(at.glass.radius).toBeCloseTo(15.3, 1);
  });

  it("never leaves the screen or tears the glass off the cover on its way", () => {
    for (const width of WIDTHS) {
      let last = -1;
      for (let step = 0; step <= 50; step += 1) {
        const { cover, glass } = bottom(width, { away: step / 50 });
        expect(cover.x).toBeGreaterThanOrEqual(last);
        last = cover.x;
        expect(glass.x + glass.width).toBeLessThanOrEqual(width - 10 + 1e-6);
        expect(glass.x + glass.width).toBeGreaterThanOrEqual(width - EDGE + RIM - 1e-6);
        expect(cover.x).toBeGreaterThanOrEqual(glass.x - 1.001);
        expect(cover.x + cover.size).toBeLessThanOrEqual(glass.x + glass.width + 0.001);
        expect(cover.y + cover.size).toBeLessThanOrEqual(-10);
      }
    }
  });

  it("is a column in the middle of a wide screen", () => {
    const { glass } = bottom(1000, { away: 0 });
    expect([glass.x, glass.x + glass.width]).toEqual([241, 760]);
    const lone = bottom(1000, { away: 1 }).glass;
    expect(lone.x + lone.width).toBe(760);
  });

  it("shows only the cover before the glass comes out of it", () => {
    const { cover, glass } = bottom(385, { away: 0, out: 0 });
    expect(glass.x + glass.width).toBeLessThanOrEqual(cover.x + cover.size);
  });

  it("is what a message keeps clear of", () => {
    expect(bottom(385, { away: 0 }).clear).toBe(170);
    expect(bottom(385, { away: 1 }).clear).toBe(88);
  });
});

describe("the player's frame", () => {
  const from = { x: 10, y: 570, width: 365, height: 76, radius: 14 };

  it("is the small player when it is closed and the screen when it is open", () => {
    expect(playerFrame(from, 385, 734, 0)).toEqual({ top: 570, right: 10, bottom: 88, left: 10, radius: 14 });
    expect(playerFrame(from, 385, 734, 1)).toEqual({ top: 0, right: 0, bottom: 0, left: 0, radius: 0 });
  });

  it("only grows", () => {
    let last = playerFrame(from, 385, 734, 0);
    for (let step = 1; step <= 20; step += 1) {
      const next = playerFrame(from, 385, 734, step / 20);
      for (const side of ["top", "right", "bottom", "left"] as const) expect(next[side]).toBeLessThanOrEqual(last[side]);
      last = next;
    }
  });
});

describe("the one cover", () => {
  const small = { x: 49, y: 608, size: 76 };
  const deck = { x: 192, y: 260, size: 324 };
  const parked = { x: 42, y: 90, size: 52 };
  const cover = (moves: Partial<CoverMoves>) =>
    coverAt(small, 18, deck, parked, { open: 0, up: 0, square: 0, lone: 0, ...moves });

  it("is the small player's, then the player's, then small over the queue", () => {
    expect(cover({})).toEqual({ ...small, corners: 18, disc: 0 });
    expect(cover({ open: 1 })).toEqual({ ...deck, corners: 50, disc: 1 });
    expect(cover({ open: 1, up: 1 })).toEqual({ ...parked, corners: 50, disc: 1 });
  });

  it("is round at the end of the page too, but a sleeve nowhere", () => {
    expect(cover({ lone: 1 }).disc).toBe(1);
    expect(cover({ lone: 1, square: 1 }).disc).toBe(0);
    const sleeve = cover({ open: 1, square: 1 });
    expect(sleeve.disc).toBe(0);
    expect(sleeve.corners).toBeCloseTo(1.3, 5);
  });

  it("steps back while a sleeve is paused, not a record", () => {
    expect(cover({ open: 1, square: 1, back: 1 }).size).toBeCloseTo(324 * 0.945, 5);
    expect(cover({ open: 1, back: 1 }).size).toBe(324);
    expect(cover({ open: 1, up: 1, square: 1, back: 1 }).size).toBe(52);
  });

  it("goes with a swipe only in the player", () => {
    expect(cover({ slid: 80 }).x).toBe(small.x);
    expect(cover({ open: 1, slid: 80 }).x).toBe(deck.x + 80);
  });
});

describe("small things", () => {
  it("draws the progress along the glass and round the cover", () => {
    expect(edgePath(bottom(385, { away: 0 }))).toBe("M67.0 1.25H350.0A12.8 12.8 0 0 1 362.8 14.0");
    expect(ringPath(false)).toBe("M33 1.25A31.75 31.75 0 1 1 32.99 1.25");
    expect(ringPath(true)).toMatch(/^M33 1\.25H.*Z$/);
  });

  it("gives less towards the screen's edge", () => {
    expect(tug(0)).toEqual({ nudge: 0, roll: 0 });
    expect(tug(400).nudge).toBeCloseTo(14, 1);
    expect(tug(-400).nudge).toBeCloseTo(-26, 1);
    expect(tug(30).roll).toBeGreaterThan(20);
  });

  it("holds a white sleeve's glow down and leaves a dark one alone", () => {
    expect(glowFor(1)).toBeCloseTo(0.36, 2);
    expect(glowFor(0.05)).toBe(1);
    expect(glowFor(undefined)).toBe(0.6);
  });
});
