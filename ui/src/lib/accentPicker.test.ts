import { describe, expect, it } from "vitest";
import { cleanCode, fromCode, toCode } from "./accentPicker";
import { hexToOklch } from "./rack/lamp";

describe("accentPicker", () => {
  it("reads a code the way the backend does", () => {
    expect(cleanCode(" #1F9ede ")).toBe("#1f9ede");
    expect(cleanCode("1f9ede")).toBe("#1f9ede");
    expect(cleanCode("#fa0")).toBe("#ffaa00");
    for (const junk of ["", "#", "#12", "#12345", "#gggggg", "red", "##1f9ede"]) expect(cleanCode(junk)).toBeNull();
  });

  it("shows a colour on the sliders and makes it again from there", () => {
    for (const code of ["#e8a868", "#1f9ede", "#dc143c", "#4b7a2f"]) {
      const again = hexToOklch(toCode(fromCode(code)!))!;
      const [l, c, h] = hexToOklch(code)!;
      expect(again[0]).toBeCloseTo(l, 1);
      expect(Math.abs(again[1] - c)).toBeLessThan(0.012);
      expect(Math.abs(again[2] - h)).toBeLessThan(3);
    }
  });

  it("reaches a strong colour at every hue, and grey at no strength", () => {
    for (let hue = 0; hue < 360; hue += 30) {
      const [l, c] = hexToOklch(toCode({ l: 0.7, hue, strength: 100 }))!;
      expect(c).toBeGreaterThan(0.09);
      expect(Math.abs(l - 0.7)).toBeLessThan(0.02);
      expect(hexToOklch(toCode({ l: 0.7, hue, strength: 0 }))![1]).toBeLessThan(0.005);
    }
  });

  it("keeps the hue slider where it is for a grey", () => {
    const blue = fromCode("#1f9ede")!;
    expect(fromCode("#808080", blue)).toEqual({ l: expect.closeTo(0.6, 1), hue: blue.hue, strength: 0 });
    expect(fromCode("nonsense", blue)).toBeNull();
  });
});
