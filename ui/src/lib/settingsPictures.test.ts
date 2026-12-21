import { describe, expect, it } from "vitest";
import { crossfadePaths, FADE_BOX, LEVEL_ALBUM, levelBars } from "./settingsPictures";

const mean = (values: number[]) => values.reduce((sum, one) => sum + one, 0) / values.length;
const albums = (bars: number[]) => [bars.slice(0, LEVEL_ALBUM), bars.slice(LEVEL_ALBUM)];
const steps = (bars: number[]) => bars.slice(1).map((bar, i) => bar - bars[i]);

describe("levelBars", () => {
  it("brings every track to one level in Track", () => {
    expect(new Set(levelBars("track")).size).toBe(1);
  });

  it("levels the albums in Album and keeps the steps between their tracks", () => {
    const [loud, quiet] = albums(levelBars("off"));
    const [first, second] = albums(levelBars("album"));
    expect(mean(loud)).toBeGreaterThan(mean(quiet));
    expect(mean(first)).toBeCloseTo(mean(second));
    steps(first).forEach((step, i) => expect(step).toBeCloseTo(steps(loud)[i]));
    steps(second).forEach((step, i) => expect(step).toBeCloseTo(steps(quiet)[i]));
  });

  it("keeps every bar inside the picture", () => {
    for (const mode of ["off", "track", "album"] as const) {
      for (const bar of levelBars(mode)) {
        expect(bar).toBeGreaterThan(0);
        expect(bar).toBeLessThanOrEqual(1);
      }
    }
  });
});

describe("crossfadePaths", () => {
  /// The x range a path covers.
  const range = (path: string) => {
    const xs = [...path.matchAll(/[ML]([\d.]+) /g)].map((match) => Number(match[1]));
    return [Math.min(...xs), Math.max(...xs)];
  };
  const middle = FADE_BOX.width / 2;

  it("is a straight cut in the middle at 0", () => {
    const { out, into } = crossfadePaths(0);
    expect(range(out)[1]).toBe(middle);
    expect(range(into)[0]).toBe(middle);
  });

  it("overlaps around the middle, twice as wide for twice the time", () => {
    const overlap = (ms: number) => {
      const { out, into } = crossfadePaths(ms);
      const [from, to] = [range(into)[0], range(out)[1]];
      expect((from + to) / 2).toBeCloseTo(middle);
      return to - from;
    };
    expect(overlap(6000)).toBeGreaterThan(0);
    expect(overlap(12_000)).toBeCloseTo(2 * overlap(6000));
  });

  it("fits the longest crossfade in the picture", () => {
    const { out, into } = crossfadePaths(12_000);
    expect(range(into)[0]).toBeGreaterThan(range(out)[0]);
    expect(range(out)[1]).toBeLessThan(range(into)[1]);
  });
});