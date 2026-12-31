import { describe, expect, it } from "vitest";
import { glowFor, hardest, lightFor, type Room } from "./tones";

/// `ceiling_l` as `composite_ceiling` in palette.rs has it for a sleeve of one grey.
function measured(tone: number, room: Room): number {
  const [share, veil] = room === "dark" ? ([0.55, [0x17, 0x12, 0x0e]] as const) : ([0.84, [0xf6, 0xf1, 0xea]] as const);
  const [r, g, b] = veil.map((v) => {
    const seen = Math.round(tone * 255 * (1 - share) + v * share) / 255;
    return seen <= 0.04045 ? seen / 12.92 : ((seen + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

describe("a cover's tone", () => {
  it("is what the PC measured, without the room's veil over it", () => {
    for (const room of ["dark", "light"] as const) {
      for (const tone of [0, 0.25, 0.5, 0.98]) expect(hardest(measured(tone, room), room)).toBeCloseTo(tone, 1);
    }
  });
});

describe("the dark room", () => {
  it("holds a white sleeve down to the middle and leaves an ordinary one alone", () => {
    expect(lightFor(hardest(measured(0.98, "dark"), "dark"), "dark")).toBeCloseTo(0.48, 1);
    expect(lightFor(0.45, "dark")).toBe(1);
    expect(lightFor(undefined, "dark")).toBe(1);
  });

  it("dims a white sleeve's glow in the glass, and a dark one's not", () => {
    expect(glowFor(hardest(measured(0.98, "dark"), "dark"), "dark")).toEqual({ light: expect.closeTo(0.37, 1), strength: 0.86 });
    expect(glowFor(0.2, "dark").light).toBe(1);
    expect(glowFor(undefined, "dark").light).toBe(0.6);
  });
});

describe("the light room", () => {
  it("changes no cover behind the pages", () => {
    for (const tone of [undefined, 0, 0.5, 1]) expect(lightFor(tone, "light")).toBe(1);
  });

  it("lays a black sleeve's glow on thinner, and never brightens or dims one", () => {
    expect(glowFor(0, "light")).toEqual({ light: 1, strength: expect.closeTo(0.316, 2) });
    expect(glowFor(0.45, "light").strength).toBeCloseTo(0.6, 2);
    expect(glowFor(0.95, "light")).toEqual({ light: 1, strength: 0.86 });
  });

  it("leaves enough light under the ink for a title, whatever the cover", () => {
    for (let tone = 0; tone <= 1; tone += 0.1) {
      const { strength } = glowFor(tone, "light");
      expect(tone * strength + 0.95 * (1 - strength)).toBeGreaterThan(0.62);
    }
  });
});
