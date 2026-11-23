// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import type { StreamMeta } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import type { SleepTimer } from "../sleepTimer.svelte";
import type { Toasts } from "../toasts.svelte";
import { fakePlayer, queueItem } from "../test/fakes";
import RackShell from "./RackShell.svelte";

// The shell's own readouts are what these tests read; its heavy children are drawn in the browser.
vi.mock("../api", () => ({ api: new Proxy({}, { get: () => vi.fn(async () => null) }) }));
vi.mock("./AmpUnit.svelte", () => ({ default: () => {} }));
vi.mock("./DeckUnit.svelte", () => ({ default: () => {} }));
vi.mock("./EqUnit.svelte", () => ({ default: () => {} }));
vi.mock("./ChangerUnit.svelte", () => ({ default: () => {} }));
vi.mock("./RackStrip.svelte", () => ({ default: () => {} }));
vi.mock("./meters/LevelRecorder.svelte", () => ({ default: () => {} }));
vi.mock("./meters/TunerDial.svelte", () => ({ default: () => {} }));
vi.mock("./meters/SpectrumMeter.svelte", () => ({ default: () => {} }));
vi.mock("./levels.svelte", () => ({ levels: { use: () => () => {}, snapshot: {} } }));
vi.mock("../RoutedPage.svelte", () => ({ default: () => {} }));
vi.mock("../components/PlaylistTree.svelte", () => ({ default: () => {} }));
vi.mock("../components/QueueRail.svelte", () => ({ default: () => {} }));
vi.mock("../components/Cover.svelte", () => ({ default: () => {} }));
vi.mock("../components/Logo.svelte", () => ({ default: () => {} }));
vi.mock("../components/SleepTimerControl.svelte", () => ({ default: () => {} }));

beforeAll(() => {
  // jsdom has no media queries or layout observers; the shell reads both at mount.
  window.matchMedia ??= (query: string) =>
    ({
      matches: false,
      media: query,
      onchange: null,
      addListener() {},
      removeListener() {},
      addEventListener() {},
      removeEventListener() {},
      dispatchEvent: () => false,
    }) as unknown as MediaQueryList;
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(cleanup);

const flac: StreamMeta = {
  quality: null,
  codec: "flac",
  sample_rate: 96_000,
  bit_depth: 24,
  channels: 2,
  bitrate_kbps: 4_608,
};
const tidal: StreamMeta = { ...flac, quality: "max" };
const LINE = "FLAC · 96 kHz · 24-bit";

function shell(state: Parameters<typeof fakePlayer>[0]) {
  const nav = {
    route: { name: "home" },
    nowPlayingOpen: true,
    toggleNowPlaying: vi.fn(),
    closeNowPlaying: vi.fn(),
    goto: vi.fn(),
  } as unknown as Nav;
  render(RackShell, {
    nav,
    player: fakePlayer(state),
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    playlistActions: {} as never,
    collection: {} as never,
    collectionActions: {} as never,
    toasts: { show: vi.fn() } as unknown as Toasts,
    qualityDisplay: "detailed",
    mini: { enter: vi.fn() } as unknown as Mini,
    sleepTimer: { mode: "off", remainingMs: null, totalMinutes: null } as unknown as SleepTimer,
    error: "",
    onLogout: vi.fn(),
    tidalSignedIn: true,
    onSignedIn: vi.fn(),
    onTidalRemoved: vi.fn(),
    onQualityDisplay: vi.fn(),
  });
}

describe("the Rack's signal path and info quality (V2-D18)", () => {
  it("shows a local file's signal path as Local with its format line, and the line as its quality", () => {
    shell({ current: queueItem("local:f3k9a"), stream: flac, preferred_quality: "lossless" });
    expect(screen.getByText("Local")).toBeTruthy();
    expect(screen.queryByText("TIDAL")).toBeNull();
    expect(screen.getAllByText(LINE).length).toBeGreaterThanOrEqual(2);
  });

  it("keeps the TIDAL lamp and the TIDAL tier for a TIDAL stream", () => {
    shell({ current: queueItem(1), stream: tidal, preferred_quality: "lossless" });
    expect(screen.getByText("TIDAL")).toBeTruthy();
    expect(screen.getByText("MAX")).toBeTruthy();
    expect(screen.queryByText("Local")).toBeNull();
  });
});
