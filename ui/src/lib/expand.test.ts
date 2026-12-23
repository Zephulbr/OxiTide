// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { expand, EXPAND_MS, switching, whenSettled } from "./expand";

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
});
afterEach(() => {
  vi.runAllTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("holds the newest colours until a mode change has settled, then lets them through", () => {
  const seen: string[] = [];
  whenSettled(() => seen.push("now"));
  switching();
  expect(document.documentElement.dataset.switching).toBe("");
  whenSettled(() => seen.push("old"));
  whenSettled(() => seen.push("new"));
  vi.advanceTimersByTime(EXPAND_MS);
  expect(seen).toEqual(["now"]);
  // Another change starts the time again.
  switching();
  vi.advanceTimersByTime(EXPAND_MS);
  expect(seen).toEqual(["now"]);
  vi.advanceTimersByTime(200);
  expect(seen).toEqual(["now", "new"]);
  expect(document.documentElement.dataset.switching).toBeUndefined();
  whenSettled(() => seen.push("after"));
  expect(seen).toEqual(["now", "new", "after"]);
});

it("opens from nothing to the row's own height, and not at all when off or with reduced motion", () => {
  const row = document.createElement("div");
  row.getBoundingClientRect = () => ({ height: 80 }) as DOMRect;
  row.animate = vi.fn() as unknown as typeof row.animate;
  const open = expand(row, { gap: 9 });
  expect(open.duration).toBe(EXPAND_MS);
  expect(open.css!(0, 1)).toContain("height: 0px");
  expect(open.css!(0, 1)).toContain("margin-top: -9px");
  expect(open.css!(1, 0)).toContain("height: 80px");
  expect(open.css!(1, 0)).toContain("opacity: 1");
  expect(row.style.flexGrow).toBe("");
  expect(expand(row, { on: false })).toEqual({ duration: 0 });
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  expect(expand(row)).toEqual({ duration: 0 });
});