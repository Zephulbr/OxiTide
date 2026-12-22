import { describe, expect, it } from "vitest";
import { FLOW_BOX, flowHills } from "./flowWave";

const BANDS = ["calm", "steady", "lively"] as const;

/// The points a line passes through.
const points = (line: string) =>
  line
    .slice(1)
    .split("C")
    .map((piece) => piece.trim().split(/\s+/).slice(-2).map(Number));
const heights = (line: string) => points(line).map(([, y]) => y);
const swing = (line: string) => Math.max(...heights(line)) - Math.min(...heights(line));
const middle = (line: string) => (Math.max(...heights(line)) + Math.min(...heights(line))) / 2;
/// How often the line turns: twice per wave.
const turns = (line: string) => {
  const ys = heights(line);
  return ys.slice(1, -1).filter((y, i) => (y - ys[i]) * (ys[i + 2] - y) < 0).length;
};
const ridge = (band: (typeof BANDS)[number]) => flowHills(band)[flowHills(band).length - 1];

describe("the waves on a flow mix's cover", () => {
  it("run back from the ridge: each hill behind is smaller and higher", () => {
    for (const band of BANDS) {
      const hills = flowHills(band);
      expect(hills.length).toBeGreaterThan(5);
      for (let i = 1; i < hills.length; i += 1) {
        expect(hills[i].near).toBeGreaterThanOrEqual(hills[i - 1].near);
        expect(swing(hills[i].line)).toBeGreaterThan(swing(hills[i - 1].line));
        expect(middle(hills[i].line)).toBeGreaterThan(middle(hills[i - 1].line));
      }
    }
  });

  it("cross the whole picture and stay clear of the covers in its corner", () => {
    for (const band of BANDS) {
      for (const hill of flowHills(band)) {
        const xs = points(hill.line).map(([x]) => x);
        expect(Math.min(...xs)).toBeLessThan(0);
        expect(Math.max(...xs)).toBeGreaterThan(FLOW_BOX);
        expect(Math.min(...heights(hill.line))).toBeGreaterThan(10);
        expect(Math.max(...heights(hill.line))).toBeLessThan(FLOW_BOX * 0.72);
        // Closed below the box, so a hill hides what is behind it down to the bottom edge.
        expect(hill.body.startsWith(hill.line)).toBe(true);
        expect(hill.body).toMatch(/V1[67]\dH-\dZ$/);
        // Shaded from above its tops to below its valleys.
        expect(hill.crest).toBeLessThanOrEqual(Math.min(...heights(hill.line)) + 0.1);
        expect(hill.foot).toBeGreaterThan(Math.max(...heights(hill.line)));
      }
    }
  });

  it("go from long and low to short and tall", () => {
    const [calm, steady, lively] = BANDS.map((band) => ridge(band).line);
    expect(turns(calm)).toBeLessThan(turns(steady));
    expect(turns(steady)).toBeLessThan(turns(lively));
    expect(swing(calm)).toBeLessThan(swing(steady));
    expect(swing(steady)).toBeLessThan(swing(lively));
    // Drawn once: the same answer, not a copy.
    expect(flowHills("calm")).toBe(flowHills("calm"));
  });
});
