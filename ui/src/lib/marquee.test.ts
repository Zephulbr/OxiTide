// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  MARQUEE_HOLD_MS,
  MARQUEE_MAX_TRAVEL_MS,
  MARQUEE_SPEED_PX_S,
  MARQUEE_START_MS,
  edgeFades,
  marquee,
  marqueeTiming,
} from "./marquee";

describe("marqueeTiming", () => {
  it("travels at a fixed reading speed with a hold at each end", () => {
    const { duration, offsets } = marqueeTiming(60);
    const travel = (60 / MARQUEE_SPEED_PX_S) * 1000;
    expect(duration).toBe(2 * (MARQUEE_HOLD_MS + travel));
    expect(offsets[0] * duration).toBeCloseTo(travel);
    expect((offsets[1] - offsets[0]) * duration).toBeCloseTo(MARQUEE_HOLD_MS);
    expect((offsets[2] - offsets[1]) * duration).toBeCloseTo(travel);
    expect((1 - offsets[2]) * duration).toBeCloseTo(MARQUEE_HOLD_MS);
  });

  it("takes longer for longer overflow", () => {
    expect(marqueeTiming(60).duration).toBeGreaterThan(marqueeTiming(20).duration);
  });

  it("caps a pass, so a very long line moves faster instead of crawling", () => {
    const { duration, offsets } = marqueeTiming(2000);
    expect(offsets[0] * duration).toBeCloseTo(MARQUEE_MAX_TRAVEL_MS);
    expect(duration).toBe(2 * (MARQUEE_HOLD_MS + MARQUEE_MAX_TRAVEL_MS));
  });
});

describe("edgeFades", () => {
  it("fades only the right edge at the start", () => {
    expect(edgeFades(0, 200, 20)).toEqual({ left: 0, right: 20 });
  });
  it("grows the left fade with the run hidden past it", () => {
    expect(edgeFades(8, 200, 20)).toEqual({ left: 8, right: 20 });
  });
  it("fades both edges mid-pass", () => {
    expect(edgeFades(100, 200, 20)).toEqual({ left: 20, right: 20 });
  });
  it("drops the right fade at the end", () => {
    expect(edgeFades(195, 200, 20)).toEqual({ left: 20, right: 5 });
    expect(edgeFades(200, 200, 20)).toEqual({ left: 20, right: 0 });
  });
});

describe("marquee action", () => {
  let reducedMotion = false;

  function mount(text: string, overflow: number, title?: string) {
    const host = document.createElement("h2");
    const box = document.createElement("span");
    box.dataset.marquee = "";
    if (title) box.title = title;
    const inner = document.createElement("span");
    inner.textContent = text;
    box.append(inner);
    host.append(box);
    document.body.append(host);
    const size = { overflow };
    Object.defineProperty(box, "clientWidth", { value: 300 });
    Object.defineProperty(box, "scrollWidth", { get: () => 300 + size.overflow });
    const animate = vi.fn(() => ({ cancel() {}, onfinish: null }));
    Object.assign(inner, { animate, getAnimations: () => [] });
    const action = marquee(host);
    const fades = () => [box.style.getPropertyValue("--marquee-fl"), box.style.getPropertyValue("--marquee-fr")];
    return { host, box, inner, animate, action, size, fades };
  }

  beforeEach(() => {
    vi.useFakeTimers();
    reducedMotion = false;
    window.matchMedia = ((query: string) => ({ matches: reducedMotion, media: query })) as typeof window.matchMedia;
  });
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  it("marks an overflowing line at rest and fades only its right edge", () => {
    const { box, fades } = mount("Ado THE FIRST WORLD TOUR", 200);
    expect("marqueeClipped" in box.dataset).toBe(true);
    expect(fades()).toEqual(["0px", "20px"]);
  });

  it("leaves a line that fits unmarked and unfaded", () => {
    const { box, fades } = mount("Short", 0);
    expect("marqueeClipped" in box.dataset).toBe(false);
    expect(fades()).toEqual(["0px", "0px"]);
  });

  it("waits a short pause before sliding", () => {
    const { host, animate } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(MARQUEE_START_MS - 1);
    expect(animate).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(animate).toHaveBeenCalledOnce();
  });

  it("does not slide when the pointer leaves during the pause", () => {
    const { host, animate } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    host.dispatchEvent(new Event("pointerleave"));
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(animate).not.toHaveBeenCalled();
  });

  it("gives a clipped line its full text as a tooltip, and a line that fits none", () => {
    const long = mount("Ado  THE FIRST\nWORLD TOUR", 200);
    expect(long.box.title).toBe("Ado THE FIRST WORLD TOUR");
    const short = mount("Short", 0);
    expect(short.box.hasAttribute("title")).toBe(false);
  });

  it("keeps the fade and tooltip but does not move under reduced motion", () => {
    reducedMotion = true;
    const { host, box, animate, fades } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(animate).not.toHaveBeenCalled();
    expect(box.title).toBe("Ado THE FIRST WORLD TOUR");
    expect(fades()).toEqual(["0px", "20px"]);
  });

  it("leaves a line's own title alone", () => {
    const { box } = mount("Ado THE FIRST WORLD TOUR", 200, "Set by the page");
    expect(box.title).toBe("Set by the page");
  });

  it("re-measures when the text changes", async () => {
    const { box, inner, size, fades } = mount("Ado THE FIRST WORLD TOUR", 200);
    size.overflow = 0;
    inner.textContent = "Short";
    await Promise.resolve();
    expect("marqueeClipped" in box.dataset).toBe(false);
    expect(box.hasAttribute("title")).toBe(false);
    expect(fades()).toEqual(["0px", "0px"]);
  });

  it("stops a pending slide when destroyed", () => {
    const { host, animate, action } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    action.destroy();
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(animate).not.toHaveBeenCalled();
  });
});
