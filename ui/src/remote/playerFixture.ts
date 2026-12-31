import { render } from "@testing-library/svelte";
import { vi } from "vitest";
import type { QueueItem, RemoteState } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import Player from "./components/Player.svelte";
import { FRAME_KEY, REMOTE_KEY, type Frame } from "./context";
import { keepsThings } from "./pageFixture";
import { Nav } from "./nav.svelte";
import { Shell } from "./shell";
import { RemoteStore } from "./store.svelte";

/// For tests only: the open player on a phone of 384 × 800, without the rest of the page.

/// Where the player has its big cover there. jsdom has no layout, so the box round it is given one.
export const DECK = { x: 177, y: 202, size: 324 };

/// A layer that is open, without the steps of Back that go with it.
export function openFrame(): Frame {
  const nav = new Nav();
  nav.open = ["player"];
  const shell = new Shell();
  shell.empty = false;
  shell.resize({ width: 384, height: 800, base: 800 });
  shell.player.set(1);
  return { nav, shell };
}

export function song(id: number, patch: Partial<QueueItem> = {}): QueueItem {
  return { track_id: `tidal:${id}`, title: `Song ${id}`, artist: `Artist ${id}`, album: "Album", duration_secs: 200, ...patch };
}

export function playing(patch: Partial<RemoteState> = {}): RemoteState {
  return {
    loggedIn: true,
    playing: false,
    buffering: false,
    current: { trackId: "tidal:2", title: "Song 2", artist: "Artist 2", album: "Album", cover: null, durationSecs: 200 },
    currentIndex: 1,
    positionMs: 50_000,
    durationMs: 200_000,
    volume: 0.5,
    volumeFixed: false,
    shuffle: false,
    repeat: "off",
    queueLen: 3,
    queueRev: 1,
    stream: null,
    bitPerfect: false,
    dspStages: [],
    ...patch,
  };
}

/// What jsdom lacks, and a phone set to less motion: no animation has to be waited for.
export function standInForLayout() {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query.includes("reduced-motion"),
    addEventListener() {},
    removeEventListener() {},
  }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  const wide = (of: number) =>
    function (this: HTMLElement) {
      return this.classList.contains("deck") ? of : 0;
    };
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(wide(DECK.size + 30));
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(wide(DECK.size + 80));
  // The seek line is 300 px long.
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(function (this: Element) {
    return this.classList.contains("seek") ? 300 : 0;
  });
  keepsThings();
  // The first time it opens it shows where the volume is; that is not what is tested.
  localStorage.setItem("oxi.volumeTurn", "1");
}

/// Takes all of that away again.
export function noStandIns() {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
}

export function openPlayer(patch: Partial<RemoteState> = {}, api: Partial<RemoteApi> = {}, rows = [1, 2, 3].map((id) => song(id))) {
  const quiet = () => vi.fn(async () => {});
  const full = {
    getTrack: vi.fn(async () => ({ artists: [] })),
    getFavoriteIds: vi.fn(async () => ({ tracks: [], albums: [], artists: [], playlists: [] })),
    getFavoriteRefs: vi.fn(async () => ({ tracks: [], albums: [], artists: [] })),
    getLyrics: vi.fn(async () => null),
    outputs: vi.fn(async () => []),
    setVolume: quiet(),
    seek: quiet(),
    next: quiet(),
    prev: quiet(),
    queueJump: quiet(),
    queueRemove: quiet(),
    queueInsert: quiet(),
    queueClearNext: quiet(),
    setSleepTimer: quiet(),
    fadeAndPause: quiet(),
    ...api,
  } as unknown as RemoteApi;
  const state = playing({ queueLen: rows.length, ...patch });
  const store = new RemoteStore({
    call: (async (method: string) => {
      if (method !== "get_queue_page") throw new Error(`unexpected ${method}`);
      return { items: rows, total: rows.length, offset: 0, limit: 100, currentIndex: state.currentIndex, queueRev: state.queueRev };
    }) as never,
  });
  store.applyState(state, true);
  const actions = new RemoteActions(full);
  const frame = openFrame();
  const context = new Map<unknown, unknown>([
    [REMOTE_KEY, { api: full, store, actions }],
    [FRAME_KEY, frame],
  ]);
  const onsettle = vi.fn();
  const view = render(Player, { props: { near: true, onsettle }, context });
  return { api: full, store, actions, context, onsettle, view, ...frame };
}

let clock = 1000;

/// A finger that goes down on what `selector` finds at the first of `points` and along the others, one every
/// `every` ms. Without `lift` it stays down.
export function stroke(selector: string, points: readonly (readonly [number, number])[], { every = 40, lift = true } = {}) {
  const node = document.querySelector(selector)!;
  const send = (type: string, [x, y]: readonly [number, number]) => {
    const event = new PointerEvent(type, {
      bubbles: true,
      cancelable: true,
      pointerId: 1,
      isPrimary: true,
      clientX: x,
      clientY: y,
    });
    Object.defineProperty(event, "timeStamp", { value: clock });
    node.dispatchEvent(event);
    clock += every;
  };
  send("pointerdown", points[0]);
  for (const point of points.slice(1)) send("pointermove", point);
  const last = points[points.length - 1];
  if (lift) send("pointerup", last);
  return { lift: () => send("pointerup", last), lose: () => send("pointercancel", last) };
}

/// Places on a circle round the big cover, `from` to `to` in degrees from the top, clockwise.
export function round(from: number, to: number, arm = DECK.size * 0.45, steps = 24): [number, number][] {
  return Array.from({ length: steps + 1 }, (_, i) => {
    const angle = ((from + ((to - from) * i) / steps) * Math.PI) / 180;
    return [DECK.x + Math.sin(angle) * arm, DECK.y - Math.cos(angle) * arm];
  });
}
