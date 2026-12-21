import { describe, expect, it } from "vitest";
import { choiceKey } from "./choiceKeys";

describe("choiceKey", () => {
  it("steps with the arrows and wraps at both ends", () => {
    expect(choiceKey("ArrowRight", 0, 3)).toBe(1);
    expect(choiceKey("ArrowDown", 2, 3)).toBe(0);
    expect(choiceKey("ArrowLeft", 1, 3)).toBe(0);
    expect(choiceKey("ArrowUp", 0, 3)).toBe(2);
  });

  it("goes to the ends with Home and End", () => {
    expect(choiceKey("Home", 2, 3)).toBe(0);
    expect(choiceKey("End", 0, 3)).toBe(2);
  });

  it("leaves every other key alone", () => {
    for (const key of ["Tab", "Enter", " ", "a"]) expect(choiceKey(key, 0, 3)).toBeNull();
  });
});