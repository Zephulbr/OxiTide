// @vitest-environment jsdom
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const look = vi.hoisted(() => ({ state: null as unknown as Record<string, unknown> }));
vi.mock("./appearance.svelte", () => ({
  get appearance() {
    return look.state;
  },
}));
vi.mock("./coverPalettes", () => ({
  coverPalette: async () => ({ backdrop: "#8a3a2a", primary: "#e08060" }),
}));

import { createTintLayer } from "./tintLayer.svelte";

let stop = () => {};
beforeEach(() => {
  document.body.innerHTML = '<div id="tint"></div>';
  const state = $state({
    material: "acrylic" as string | null,
    resolvedTheme: "dark",
    glass: { tint_color: "cover" },
    tintAlpha: 20,
  });
  look.state = state;
});
afterEach(() => {
  stop();
  document.documentElement.removeAttribute("style");
});

const start = () => {
  const player = { state: { current: { cover: "tidal:1" } } } as unknown as Parameters<typeof createTintLayer>[0];
  stop = $effect.root(() => createTintLayer(player));
  flushSync();
};
const shown = () => document.getElementById("tint")!.style.backgroundColor;
const shared = () => document.documentElement.style.getPropertyValue("--glass-tint");

describe("the tint layer", () => {
  it("gives the panels' dim the colour it paints", async () => {
    start();
    expect([shown(), shared()]).toEqual(["", ""]);
    await vi.waitFor(() => expect(shared()).toMatch(/^#[0-9a-f]{6}$/));
    const probe = document.createElement("i");
    probe.style.backgroundColor = shared();
    expect(shown()).toBe(probe.style.backgroundColor);
  });

  it("falls back to the room's colour with Room", async () => {
    start();
    await vi.waitFor(() => expect(shared()).not.toBe(""));
    (look.state.glass as { tint_color: string }).tint_color = "room";
    flushSync();
    expect([shown(), shared()]).toEqual(["", ""]);
  });
});
