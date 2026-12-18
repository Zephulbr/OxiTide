// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  MARQUEE_HOLD_MS,
  MARQUEE_MAX_TRAVEL_MS,
  MARQUEE_SPEED_PX_S,
  MARQUEE_START_MS,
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
    expect(marqueeTiming(200).duration).toBeLessThanOrEqual(marqueeTiming(400).duration);
    expect(marqueeTiming(60).duration).toBeGreaterThan(marqueeTiming(20).duration);
  });

  it("caps a pass, so a very long line moves faster instead of crawling", () => {
    const { duration, offsets } = marqueeTiming(2000);
    expect(offsets[0] * duration).toBeCloseTo(MARQUEE_MAX_TRAVEL_MS);
    expect(duration).toBe(2 * (MARQUEE_HOLD_MS + MARQUEE_MAX_TRAVEL_MS));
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
    Object.defineProperty(box, "clientWidth", { value: 300 });
    Object.defineProperty(box, "scrollWidth", { value: 300 + overflow });
    const animate = vi.fn(() => ({ cancel() {}, onfinish: null }));
    Object.assign(inner, { animate, getAnimations: () => [] });
    const action = marquee(host);
    return { host, box, inner, animate, action };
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

  it("keeps the ellipsis through the first pause, then slides", () => {
    const { host, box, inner, animate } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(MARQUEE_START_MS - 1);
    expect(box.style.textOverflow).toBe("");
    expect(inner.style.display).toBe("");
    expect(animate).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1);
    expect(box.style.textOverflow).toBe("clip");
    expect(inner.style.display).toBe("inline-block");
    expect(animate).toHaveBeenCalledOnce();
  });

  it("does not slide when the pointer leaves during the first hold", () => {
    const { host, box, animate } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    host.dispatchEvent(new Event("pointerleave"));
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(animate).not.toHaveBeenCalled();
    expect(box.style.textOverflow).toBe("");
  });

  it("gives a clipped line its full text as a tooltip, and a line that fits none", () => {
    const long = mount("Ado  THE FIRST\nWORLD TOUR", 200);
    long.host.dispatchEvent(new Event("pointerenter"));
    expect(long.box.title).toBe("Ado THE FIRST WORLD TOUR");

    const short = mount("Short", 0);
    short.host.dispatchEvent(new Event("pointerenter"));
    expect(short.box.hasAttribute("title")).toBe(false);
  });

  it("shows the tooltip but does not move under reduced motion", () => {
    reducedMotion = true;
    const { host, box, animate } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(box.title).toBe("Ado THE FIRST WORLD TOUR");
    expect(animate).not.toHaveBeenCalled();
    expect(box.style.textOverflow).toBe("");
  });

  it("leaves a line's own title alone", () => {
    const { host, box } = mount("Ado THE FIRST WORLD TOUR", 200, "Set by the page");
    host.dispatchEvent(new Event("pointerenter"));
    expect(box.title).toBe("Set by the page");
  });

  it("stops a pending slide when destroyed", () => {
    const { host, animate, action } = mount("Ado THE FIRST WORLD TOUR", 200);
    host.dispatchEvent(new Event("pointerenter"));
    action.destroy();
    vi.advanceTimersByTime(MARQUEE_START_MS * 2);
    expect(animate).not.toHaveBeenCalled();
  });
});
