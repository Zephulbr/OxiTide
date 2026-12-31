// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { StreamMeta } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import { menu } from "../menu.svelte";
import { playSource } from "../playSource.svelte";
import type { SleepTimer } from "../sleepTimer.svelte";
import { fakePlayer, queueItem } from "../test/fakes";
import PlayerBar from "./PlayerBar.svelte";

vi.mock("../api", () => ({
  api: {
    getTrack: vi.fn(async () => ({ album: { id: 42 } })),
    setPlaySource: vi.fn(async () => {}),
    setPreferredQuality: vi.fn(async () => {}),
    setOutputDevice: vi.fn(async () => {}),
    getOutputDevices: vi.fn(async () => ({
      system_default: { now: null, mode: "shared" },
      devices: [],
      pinned: [],
      selected: "",
      icons: true,
      volume_warning: true,
      moved: [],
    })),
  },
}));

const localFlac: StreamMeta = {
  quality: null,
  codec: "flac",
  sample_rate: 44_100,
  bit_depth: 16,
  channels: 2,
  bitrate_kbps: 1_004,
};
const tidalLossless: StreamMeta = { ...localFlac, quality: "lossless" };

function setup(state: Parameters<typeof fakePlayer>[0]) {
  const nav = {
    route: { name: "home" },
    queueOpen: false,
    goto: vi.fn(),
    closeNowPlaying: vi.fn(),
    toggleNowPlaying: vi.fn(),
    toggleQueue: vi.fn(),
  } as unknown as Nav;
  render(PlayerBar, {
    player: fakePlayer(state),
    qualityDisplay: "detailed",
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    nav,
    mini: { enter: vi.fn() } as unknown as Mini,
    sleepTimer: { mode: "off", remainingMs: null, totalMinutes: null } as unknown as SleepTimer,
  });
  return nav;
}

describe("PlayerBar: the playing track's menu (V2-D15)", () => {
  const openMenu = () => fireEvent.contextMenu(document.querySelector(".now") as HTMLElement);

  it("offers Similar vibe for a local file, opening its mix", async () => {
    const nav = setup({ current: { ...queueItem(1), track_id: "local:f3k9a" }, stream: localFlac });
    await openMenu();
    const item = menu.open?.items.find((entry) => entry.id === "similar-vibe");
    expect(item?.label).toBe("Similar vibe");
    item?.run();
    expect(nav.closeNowPlaying).toHaveBeenCalled();
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-mix", id: "similar:f3k9a" });
  });

  it("offers no Similar vibe for a TIDAL track", async () => {
    setup({ stream: tidalLossless });
    await openMenu();
    expect(menu.open?.items.length).toBeGreaterThan(0);
    expect(menu.open?.items.some((entry) => entry.id === "similar-vibe")).toBe(false);
  });
});

/** The quality menu opens after the output list loads (a microtask or two). */
async function settle() {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

afterEach(() => {
  cleanup();
  menu.close(false);
  playSource.set(null);
});
beforeEach(() => vi.clearAllMocks());

describe("PlayerBar: a local file's quality menu (V2-D18)", () => {
  it("offers no streaming tiers, and its note is the file's format line", async () => {
    setup({
      current: { ...queueItem(1), track_id: "local:f3k9a" },
      stream: localFlac,
      preferred_quality: "lossless",
      output_mode: "shared",
    });
    await fireEvent.click(screen.getByRole("button", { name: /^Streaming quality/ }));
    await settle();
    expect(menu.open?.items.map((item) => item.id)).toEqual(["quality-now", "quality-settings"]);
    expect(menu.open?.items.find((item) => item.id === "quality-now")?.label).toBe(
      "FLAC · 44.1 kHz · 16-bit, Shared output",
    );
  });

  it("keeps the streaming tiers for a TIDAL stream", async () => {
    setup({ stream: tidalLossless, preferred_quality: "lossless", output_mode: "shared" });
    await fireEvent.click(screen.getByRole("button", { name: /^Streaming quality/ }));
    await settle();
    expect(menu.open?.items.map((item) => item.id)).toEqual([
      "quality-max",
      "quality-lossless",
      "quality-high",
      "quality-low",
      "quality-now",
      "quality-settings",
    ]);
  });
});
