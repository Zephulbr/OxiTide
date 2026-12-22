import { describe, expect, it } from "vitest";
import { FLOW_BOX, flowCords } from "./flowWave";

/// The heights a path passes through.
const heights = (path: string) =>
  path
    .slice(1)
    .split("C")
    .map((piece) => Number(piece.trim().split(/\s+/).pop()));
const swing = (path: string) => Math.max(...heights(path)) - Math.min(...heights(path));
/// How often the line turns: twice per wave.
const turns = (path: string) => {
  const ys = heights(path);
  return ys.slice(1, -1).filter((y, i) => (y - ys[i]) * (ys[i + 2] - y) < 0).length;
};

describe("the lines of a flow mix's cover", () => {
  it("are three cords per band, the nearest last, thickest and with the widest swing", () => {
    for (const band of ["calm", "steady", "lively"] as const) {
      const cords = flowCords(band);
      expect(cords).toHaveLength(3);
      for (let i = 1; i < cords.length; i += 1) {
        expect(cords[i].width).toBeGreaterThan(cords[i - 1].width);
        expect(swing(cords[i].path)).toBeGreaterThan(swing(cords[i - 1].path));
      }
      // Inside the picture, clear of the covers in its corner.
      expect(Math.min(...cords.flatMap((cord) => heights(cord.path)))).toBeGreaterThan(20);
      expect(Math.max(...cords.flatMap((cord) => heights(cord.path)))).toBeLessThan(FLOW_BOX * 0.65);
    }
  });

  it("go from long and low to short and tall", () => {
    const [calm, steady, lively] = (["calm", "steady", "lively"] as const).map((band) => flowCords(band)[2].path);
    expect(turns(calm)).toBeLessThan(turns(steady));
    expect(turns(steady)).toBeLessThan(turns(lively));
    expect(swing(calm)).toBeLessThan(swing(steady));
    expect(swing(steady)).toBeLessThan(swing(lively));
    // Drawn once: the same answer, not a copy.
    expect(flowCords("calm")).toBe(flowCords("calm"));
  });
});
