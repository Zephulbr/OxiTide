import { describe, expect, it } from "vitest";
import { COVER_RANGE, tintAlpha, tintFor } from "./glassTint";
import { hexToOklch } from "./rack/lamp";

const BRAND = "#5fc9b3";
/// Covers by their mean colour, with the accent the backend gives them.
const COVERS = {
  white: { backdrop: "#ffffff", primary: "#f4efe9" },
  black: { backdrop: "#000000", primary: "#f4efe9" },
  grey: { backdrop: "#808080", primary: "#f4efe9" },
  orange: { backdrop: "#e07a20", primary: "#f0913f" },
  sky: { backdrop: "#6fc0f0", primary: "#6fc0f0" },
  pink: { backdrop: "#f490b8", primary: "#f490b8" },
  olive: { backdrop: "#5f5532", primary: "#d6c25a" },
};
const COLOURED = ["orange", "sky", "pink", "olive"] as const;
const hueGap = (a: number, b: number) => Math.min(Math.abs(a - b), 360 - Math.abs(a - b));

describe("tintAlpha", () => {
  it("maps the slider onto 0 to 80 %", () => {
    expect([0, 25, 55, 100].map(tintAlpha)).toEqual([0, 20, 44, 80]);
  });
});

describe("tintFor", () => {
  it("is the room's own colour for Room, for no cover, and for a cover without colour", () => {
    expect(tintFor("room", COVERS.orange, "dark", 20)).toBeNull();
    expect(tintFor("cover", null, "dark", 20)).toBeNull();
    for (const cover of ["white", "black", "grey"] as const) {
      expect(tintFor("cover", COVERS[cover], "dark", 20), cover).toBeNull();
      expect(tintFor("vivid", COVERS[cover], "dark", 20), cover).toBeNull();
    }
  });

  it("takes the accent's hue when the mean has none", () => {
    const red = hexToOklch("#d83a3a")!;
    const tint = hexToOklch(tintFor("cover", { backdrop: "#f2f0f0", primary: "#d83a3a" }, "dark", 20)!)!;
    expect(hueGap(tint[2], red[2])).toBeLessThan(8);
  });

  it.each(["dark", "light"] as const)("holds the cover's lightness near the room's (%s)", (theme) => {
    const { l, c } = COVER_RANGE[theme];
    for (const cover of COLOURED) {
      const tint = hexToOklch(tintFor("cover", COVERS[cover], theme, 20)!)!;
      expect(tint[0], cover).toBeGreaterThan(l[0] - 0.01);
      expect(tint[0], cover).toBeLessThan(l[1] + 0.01);
      expect(tint[1], cover).toBeLessThan(c[1] + 0.01);
    }
  });

  it("keeps the cover's hue in both kinds", () => {
    for (const cover of COLOURED) {
      const hue = hexToOklch(COVERS[cover].backdrop)![2];
      for (const kind of ["cover", "vivid"] as const) {
        const tint = hexToOklch(tintFor(kind, COVERS[cover], "dark", 20)!)!;
        expect(hueGap(tint[2], hue), `${cover}, ${kind}`).toBeLessThan(8);
      }
    }
  });

  it("gives Vivid more colour than Cover, inside sRGB", () => {
    for (const cover of COLOURED) {
      const plain = hexToOklch(tintFor("cover", COVERS[cover], "dark", 20)!)!;
      const text = tintFor("vivid", COVERS[cover], "dark", 20)!;
      const vivid = hexToOklch(text)!;
      expect(vivid[1], cover).toBeGreaterThan(plain[1]);
      // A clipped channel would pull the lightness away from the one asked for.
      expect(vivid[0], cover).toBeCloseTo(0.4 - (5 / 30) * 0.13, 1);
      expect(text).toMatch(/^#[0-9a-f]{6}$/);
    }
  });

  it("darkens Vivid as the tint goes up, so more of it still helps the text", () => {
    const at = (alpha: number) => hexToOklch(tintFor("vivid", COVERS.orange, "dark", alpha)!)![0];
    expect(at(10)).toBeGreaterThan(at(30));
    expect(at(30)).toBeGreaterThan(at(45));
    expect(at(80)).toBeCloseTo(at(45), 2);
  });

  it("reads nothing but colours: a bad value is the room's", () => {
    expect(tintFor("cover", { backdrop: "", primary: BRAND }, "dark", 20)).toBeNull();
  });
});
