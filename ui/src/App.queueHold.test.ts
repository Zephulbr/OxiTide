// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
const blank = vi.hoisted(() => ({ default: () => {} }));
vi.mock("@tauri-apps/api/core", () => ({ invoke, isTauri: () => false }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {}, emit: async () => {} }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => new Proxy({}, { get: () => async () => () => {} }),
}));
// Only the shells and the page's own box matter here.
vi.mock("./views/Home.svelte", () => blank);
vi.mock("./lib/components/Sidebar.svelte", () => blank);
vi.mock("./lib/components/PlayerBar.svelte", () => blank);
vi.mock("./lib/components/QueueRail.svelte", () => blank);
vi.mock("./lib/components/Backdrop.svelte", () => blank);
vi.mock("./lib/components/PlaylistTree.svelte", () => blank);
vi.mock("./lib/rack/DeckUnit.svelte", () => blank);
vi.mock("./lib/rack/AmpUnit.svelte", () => blank);
vi.mock("./lib/rack/EqUnit.svelte", () => blank);

import App from "./App.svelte";
import { appearance } from "./lib/appearance.svelte";
import { glideActive, releasePageHold } from "./lib/queueTransition";

const PAGE_WIDTH = 1000;
/// What the backend answers at boot; every other command answers null.
const ANSWERS: Record<string, unknown> = {
  auth_restore: true,
  get_perf_snapshot: { active: false },
  get_sleep_timer: { mode: "off", minutes: null, leftMs: null },
  get_save_for_later_ids: { tracks: [], albums: [], artists: [], playlists: [], mixes: [], videos: 0 },
};

beforeAll(() => {
  // jsdom has no media queries, observers, animations or layout.
  window.matchMedia = ((query: string) => ({
    matches: query.includes("reduced-motion"),
    media: query,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.animate = (() => {
    const animation = { cancel() {}, pause() {}, play() {}, onfinish: null as null | (() => void) };
    setTimeout(() => animation.onfinish?.(), 5);
    return animation;
  }) as unknown as typeof Element.prototype.animate;
  const measure = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (!this.classList.contains("page")) return measure.call(this);
    // As wide as its hold says, else as wide as its column.
    return { width: parseFloat(this.style.width) || PAGE_WIDTH } as DOMRect;
  };
});

beforeEach(() => {
  invoke.mockImplementation(async (command: string) => ANSWERS[command] ?? null);
});

afterEach(() => {
  cleanup();
  releasePageHold();
});

const page = () => document.querySelector<HTMLElement>("#main .page")!;
const main = () => document.getElementById("main")!;

async function open(mode: "rack" | "instrument") {
  await appearance.setMode(mode);
  render(App);
  await vi.waitFor(() => expect(page()).toBeTruthy());
}

async function toggleQueue() {
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "q", bubbles: true }));
  await tick();
}

describe("the page's width while the queue opens and closes", () => {
  it("Rack: never held, since the queue takes a slot in the rack's column (issue #125)", async () => {
    await open("rack");
    for (const shown of [true, false, true, false]) {
      await toggleQueue();
      expect(document.querySelector(".changerunit") !== null).toBe(shown);
      expect(page().style.width).toBe("");
      expect(main().style.overflowX).toBe("");
      expect(glideActive()).toBe(false);
    }
  });

  it("docked rail: held for the glide only, and never narrower the second time", async () => {
    await open("instrument");
    for (let round = 0; round < 2; round++) {
      await toggleQueue();
      expect(page().style.width).toBe(`${PAGE_WIDTH - appearance.queueWidth}px`);
      await vi.waitFor(() => expect(glideActive()).toBe(false));
      expect(page().style.width).toBe("");
      await toggleQueue();
      await vi.waitFor(() => expect(document.querySelector("aside.queue")).toBeNull());
      expect(page().style.width).toBe("");
      expect(main().style.overflowX).toBe("");
    }
  });
});
