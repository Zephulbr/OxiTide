import { describe, expect, it } from "vitest";
import { dragBounds, sortShift, sortTarget } from "./sortGeometry";

/// Three source rows with a 4px gap; the middle one has its pages open (100px tall).
const boxes = [
  { top: 0, height: 36 },
  { top: 40, height: 100 },
  { top: 144, height: 36 },
];

describe("reordering rows of different heights", () => {
  it("keeps the dragged row inside the list", () => {
    expect(dragBounds(boxes, 0)).toEqual({ min: 0, max: 144 });
    expect(dragBounds(boxes, 1)).toEqual({ min: -40, max: 40 });
  });

  it("lands where the dragged row's middle passes the others' middles", () => {
    // The first row's middle is at 18; the tall row's middle is at 90.
    expect(sortTarget(boxes, 0, 60)).toBe(0);
    expect(sortTarget(boxes, 0, 80)).toBe(1);
    expect(sortTarget(boxes, 0, 150)).toBe(2);
    // The tall row moves up past the first one once its middle (90) passes 18.
    expect(sortTarget(boxes, 1, -80)).toBe(0);
    expect(sortTarget(boxes, 1, -40)).toBe(1);
  });

  it("reaches the last slot at the bound, not only past it", () => {
    // Equal rows: the drag stops with the dragged middle level with the last one's.
    const even = [0, 40, 80].map((top) => ({ top, height: 36 }));
    expect(sortTarget(even, 0, dragBounds(even, 0).max)).toBe(2);
    expect(sortTarget(even, 2, dragBounds(even, 2).min)).toBe(0);
    expect(sortTarget(even, 1, 0)).toBe(1);
  });

  it("keeps a row within the rows it may land among", () => {
    const even = [0, 40, 80, 120].map((top) => ({ top, height: 36 }));
    expect(dragBounds(even, 2, 2, 3)).toEqual({ min: 0, max: 40 });
    expect(dragBounds(even, 1, 0, 1)).toEqual({ min: -40, max: 0 });
  });

  it("slides the rows in between by the dragged row's pitch", () => {
    // The tall row moved to the top: the first row slides down by its height plus the gap.
    expect(sortShift(boxes, 0, 1, 0)).toBe(104);
    expect(sortShift(boxes, 2, 1, 0)).toBe(0);
    // The first row moved to the end: the others slide up by its pitch.
    expect(sortShift(boxes, 1, 0, 2)).toBe(-40);
    expect(sortShift(boxes, 2, 0, 2)).toBe(-40);
    expect(sortShift(boxes, 0, 0, 2)).toBe(0);
  });
});
