// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import type { SleepTimer } from "../sleepTimer.svelte";
import type { Toasts } from "../toasts.svelte";
import { fakePlayer, queueItem } from "../test/fakes";
import RackShell from "./RackShell.svelte";

const blank = vi.hoisted(() => ({ default: () => {} }));
// Where the queue goes is what these tests read; the other units are drawn in the browser.
vi.mock("../api", () => ({ api: new Proxy({}, { get: () => vi.fn(async () => null) }) }));
vi.mock("./AmpUnit.svelte", () => blank);
vi.mock("./DeckUnit.svelte", () => blank);
vi.mock("./EqUnit.svelte", () => blank);
vi.mock("./RackStrip.svelte", () => blank);
vi.mock("./meters/LevelRecorder.svelte", () => blank);
vi.mock("./meters/TunerDial.svelte", () => blank);
vi.mock("./meters/SpectrumMeter.svelte", () => blank);
vi.mock("./levels.svelte", () => ({ levels: { use: () => () => {}, snapshot: {} } }));
vi.mock("../RoutedPage.svelte", () => blank);
vi.mock("../components/PlaylistTree.svelte", () => blank);
vi.mock("../components/QueueRail.svelte", () => blank);
vi.mock("../components/Cover.svelte", () => blank);
vi.mock("../components/Logo.svelte", () => blank);
vi.mock("../components/SleepTimerControl.svelte", () => blank);

let folded = false;

beforeAll(() => {
  // jsdom has no media queries; the shell asks for one, the narrow-window fold.
  window.matchMedia = ((query: string) => ({
    matches: folded,
    media: query,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
});

beforeEach(() => (folded = false));
afterEach(cleanup);

const queue = Array.from({ length: 7 }, (_, i) => queueItem(i + 1));

function shell(open: { nowPlayingOpen: boolean; queueOpen: boolean }) {
  const nav = {
    route: { name: "home" },
    ...open,
    toggleNowPlaying: vi.fn(),
    closeNowPlaying: vi.fn(),
    toggleQueue: vi.fn(),
    goto: vi.fn(),
  };
  render(RackShell, {
    nav: nav as unknown as Nav,
    player: fakePlayer({ queue, current: queue[0], current_index: 0 }),
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    playlistActions: {} as never,
    collection: { root: [], error: "" } as never,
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
  return nav;
}

const changer = () => document.querySelector(".column > .changerunit");
const drawer = () => document.querySelector(".drawer");
const upNext = () => screen.queryByRole("region", { name: "Up next" });

describe("where Hi-Fi Rack shows the queue", () => {
  it("beside the turntable: the changer in the Up next slot, no drawer over the units (issue #125)", async () => {
    const nav = shell({ nowPlayingOpen: true, queueOpen: true });
    expect(changer()).toBeTruthy();
    expect(drawer()).toBeNull();
    expect(upNext()).toBeNull();
    expect(screen.getByRole("region", { name: "Now playing" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Close queue" }));
    expect(nav.toggleQueue).toHaveBeenCalledOnce();
  });

  it("beside the turntable with the queue closed: Up next", () => {
    shell({ nowPlayingOpen: true, queueOpen: false });
    expect(upNext()).toBeTruthy();
    expect(changer()).toBeNull();
    expect(drawer()).toBeNull();
  });

  it("in the compact column: the changer in the Playlists slot", () => {
    shell({ nowPlayingOpen: false, queueOpen: true });
    expect(changer()).toBeTruthy();
    expect(drawer()).toBeNull();
    expect(screen.queryByRole("region", { name: "Playlists" })).toBeNull();
  });

  it.each([true, false])("folded, with Now Playing open: %s: the drawer", (nowPlayingOpen) => {
    folded = true;
    shell({ nowPlayingOpen, queueOpen: true });
    expect(drawer()).toBeTruthy();
    expect(changer()).toBeNull();
  });
});
