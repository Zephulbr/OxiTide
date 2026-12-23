// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import CoverPicture from "./CoverPicture.svelte";
import GlassScene from "./GlassScene.svelte";
import MiniRack from "./MiniRack.svelte";
import MiniWindow, { HOVER_STEPS, LIT_MS } from "./MiniWindow.svelte";
import TrackListPicture from "./TrackListPicture.svelte";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function wait(ms: number) {
  vi.advanceTimersByTime(ms);
  await tick();
}

describe("MiniWindow", () => {
  it("draws another look with that look's own tokens, and the page's cover colours", () => {
    const { container } = render(MiniWindow, { look: { mode: "instrument", tone: "black", theme: "dark" } });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.dataset).toMatchObject({ sample: "", mode: "instrument", tone: "black", theme: "dark" });
    expect(el.style.getPropertyValue("--dyn-primary")).toBe("inherit");
    expect(el.style.getPropertyValue("--dyn-tertiary")).toBe("inherit");
  });

  it("draws the window as it is set with the page's tokens", () => {
    const { container } = render(MiniWindow, { bar: "floating", queue: "docked", hover: true, search: true });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.hasAttribute("data-sample")).toBe(false);
    expect(el.hasAttribute("data-mode")).toBe(false);
    for (const name of ["bar-floats", "queue-docks", "hover", "search"]) expect(el.classList).toContain(name);
    expect(el.classList).not.toContain("queue-floats");
    expect(el.dataset.lit).toBeUndefined();
    expect(el.classList).not.toContain("acting");
  });

  it("lights the part a setting changed, for a moment", async () => {
    vi.useFakeTimers();
    const { container, rerender } = render(MiniWindow, { bar: "docked", queue: "docked", search: false });
    const el = container.querySelector<HTMLElement>(".window")!;
    await rerender({ search: true });
    expect(el.dataset.lit).toBe("search");
    await wait(LIT_MS - 100);
    // A second change starts the time again.
    await rerender({ queue: "floating" });
    expect(el.dataset.lit).toBe("queue");
    await wait(LIT_MS - 100);
    expect(el.dataset.lit).toBe("queue");
    await wait(100);
    expect(el.dataset.lit).toBeUndefined();
  });

  it("draws the panels' glass, lights them when it changes, and not when a mode brings it", async () => {
    vi.useFakeTimers();
    const { container, rerender } = render(MiniWindow, { close: true, queue: "floating", hover: true });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.classList).toContain("close");
    expect(el.classList).not.toContain("glassy");
    expect(container.querySelectorAll(".cards > span")).toHaveLength(10);
    expect(container.querySelector(".rows")).toBeTruthy();

    await rerender({ glass: { dim: 55, blur: 28, grain: true } });
    expect(el.classList).toContain("glassy");
    expect(el.dataset.lit).toBeUndefined();
    expect(container.querySelector(".grainy")).toBeTruthy();

    await rerender({ glass: { dim: 70, blur: 28, grain: false } });
    expect(el.style.getPropertyValue("--dim")).toBe("70%");
    expect(el.dataset.lit).toBe("glass");
    // The rail opens for as long as its glass is lit, so its change shows too.
    expect(el.classList).toContain("peek");
    expect(container.querySelector(".grainy")).toBeNull();
    await wait(LIT_MS);
    expect(el.dataset.lit).toBeUndefined();
    expect(el.classList).not.toContain("peek");

    await rerender({ glass: undefined });
    expect(el.dataset.lit).toBeUndefined();
  });

  it("acts out the panels on hover once, and again under the pointer", async () => {
    vi.useFakeTimers();
    const { container, rerender } = render(MiniWindow, { queue: "docked", hover: false });
    const el = container.querySelector<HTMLElement>(".window")!;
    const at = () => ["acting", "at-side", "at-queue"].filter((name) => el.classList.contains(name));
    const [away, side, queue] = HOVER_STEPS.map((step) => step.ms);

    await fireEvent.pointerEnter(el);
    expect(at()).toEqual([]);

    await rerender({ hover: true });
    expect(at()).toEqual(["acting"]);
    await wait(away);
    expect(at()).toEqual(["acting", "at-side"]);
    await wait(side);
    expect(at()).toEqual(["acting", "at-queue"]);
    await wait(queue);
    expect(at()).toEqual([]);
    expect(el.classList).toContain("hover");

    await fireEvent.pointerEnter(el);
    expect(at()).toEqual(["acting"]);
    await rerender({ hover: false });
    expect(at()).toEqual([]);
    await wait(away + side);
    expect(at()).toEqual([]);
  });
});

describe("Glass's pictures", () => {
  const panels = { dim: 40, blur: 28 };

  it("lays the previewed window over the desktop, under its tint", async () => {
    const { container, rerender } = render(MiniWindow, { close: true, glass: { ...panels, grain: false } });
    expect(container.querySelector(".frame")).toBeNull();
    await rerender({ desk: { material: "acrylic", tintColor: "#203040", tint: 20 } });
    const el = container.querySelector<HTMLElement>(".frame .window")!;
    expect(el.classList).toContain("see");
    expect(el.style.getPropertyValue("--wash-color")).toBe("#203040");
    expect(el.style.getPropertyValue("--wash-pct")).toBe("20%");
    expect(container.querySelector(".behind .desk")).toBeTruthy();
    // Mica takes one tone from the wallpaper: nothing of the desktop shows.
    await rerender({ desk: { material: "mica", tintColor: "#203040", tint: 44 } });
    expect(container.querySelector(".behind")).toBeNull();
    expect(container.querySelector(".shade")).toBeTruthy();
  });

  it("draws a tile as Atmosphere on a desktop, whatever the page's mode", () => {
    const { container } = render(GlassScene, { material: "acrylic", tintColor: "var(--bg)", tint: 20, panels, grain: true });
    const scene = container.querySelector<HTMLElement>(".scene")!;
    expect(scene.dataset).toMatchObject({ sample: "", mode: "atmosphere", theme: "dark" });
    expect(scene.style.getPropertyValue("--dim")).toBe("40%");
    // Each material's own ground and filter: the two tiles are on the page together.
    expect(scene.style.getPropertyValue("--ground")).toBe("var(--ground-acrylic, var(--bg))");
    expect(scene.style.getPropertyValue("--hold")).toBe("url(#glass-panel-acrylic)");
    expect(container.querySelectorAll(".desk")).toHaveLength(2);
    expect(container.querySelector(".grainy")).toBeTruthy();
  });
});

describe("CoverPicture", () => {
  it("is Now Playing: the cover, the lyrics and the player bar, with no sidebar or queue", async () => {
    const { container, rerender } = render(CoverPicture, { shape: "disc", bar: "docked" });
    expect(container.querySelector(".art.disc")).toBeTruthy();
    expect(container.querySelectorAll(".lyrics > span")).toHaveLength(5);
    expect(container.querySelector(".bar")).toBeTruthy();
    for (const part of [".side", ".queue", ".page"]) expect(container.querySelector(part)).toBeNull();
    // The bar's style is Window layout's to light, not this picture's.
    await rerender({ shape: "disc", bar: "floating" });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.classList).toContain("bar-floats");
    expect(el.dataset.lit).toBeUndefined();
  });
});

describe("MiniRack", () => {
  it("is a sample of Rack, whatever the page's mode", () => {
    const { container } = render(MiniRack);
    expect(container.querySelector("[data-sample][data-mode=rack]")).toBeTruthy();
  });
});

describe("TrackListPicture", () => {
  const badges = (quality: "compact" | "detailed") => {
    const { container } = render(TrackListPicture, { separators: true, quality });
    return [...container.querySelectorAll(".badge")].map((badge) =>
      [...(badge.children.length ? badge.children : [badge])].map((part) => part.textContent).join(" "),
    );
  };

  it("shows the badges the lists show", () => {
    expect(badges("compact")).toEqual(["MAX", "LOSSLESS", "LOSSLESS"]);
    cleanup();
    expect(badges("detailed")).toEqual(["96 kHz 24-bit", "44.1 kHz 16-bit", "44.1 kHz 16-bit"]);
  });
});