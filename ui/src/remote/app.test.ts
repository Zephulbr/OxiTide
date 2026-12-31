// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { QueueItem, RemoteState, SourceInfo } from "../lib/api";
import App from "./App.svelte";
import { source } from "./pageFixture";
import { stroke } from "./playerFixture";

/// The whole phone page against a stand-in for the PC: what opens what, and where Back leads.

const row = (id: number): QueueItem => ({
  track_id: `tidal:${id}`,
  title: `Song ${id}`,
  artist: `Artist ${id}`,
  album: "Album",
  duration_secs: 200,
});

const pcState = (patch: Partial<RemoteState> = {}): RemoteState => ({
  loggedIn: true,
  playing: true,
  buffering: false,
  current: { trackId: "tidal:2", title: "Song 2", artist: "Artist 2", album: "Album", cover: null, durationSecs: 200 },
  currentIndex: 1,
  positionMs: 1000,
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
});

const album = { id: 5, title: "Loud", artists: [{ id: 9, name: "Band" }], cover: null, numberOfTracks: 1 };
const section = (title: string, id: string, name: string) => ({
  title,
  kind: "ALBUM_LIST",
  items: [{ id, title: name, item_type: "ALBUM" }],
});

let state: RemoteState;
let sources: SourceInfo[];
let calls: { method: string; params: Record<string, unknown> | null }[];
let events: Map<string, (event: { data: string }) => void>;

const answers: Record<string, () => unknown> = {
  get_remote_state: () => state,
  get_sources: () => sources,
  get_home: () => [section("For the evening", "5", "Loud")],
  get_for_you: () => [section("Because you listened", "5", "Loud")],
  get_explore: () => [section("New", "5", "Loud")],
  get_favorite_mixes: () => [],
  get_favorite_ids: () => ({ tracks: [], albums: [], artists: [], playlists: [] }),
  get_queue_page: () => ({ items: [1, 2, 3].map(row), total: 3, offset: 0, limit: 100, currentIndex: 1, queueRev: 1 }),
  get_track: () => ({ id: 2, title: "Song 2", artists: [], album: null, duration: 200 }),
  get_album: () => album,
  get_album_tracks: () => [
    { id: 11, title: "First", duration: 200, explicit: false, artists: [{ id: 9, name: "Band" }], album: { id: 5, title: "Loud", cover: null } },
  ],
  local_mixes: () => [{ id: "recent", kind: "recent", parts: {}, track_count: 12, covers: [], artists: [] }],
  local_sound_mixes: () => ({ shelves: [], analysed: 0, needed: 0 }),
  library_albums: () => ({ items: [], total: 0 }),
};
/// The PC takes its time for these.
let slow: Set<string>;

const count = (method: string) => calls.filter((call) => call.method === method).length;
const tell = (name: string, data: unknown) => events.get(name)?.({ data: JSON.stringify(data) });
const settled = (ms = 30) => new Promise((resolve) => setTimeout(resolve, ms));

beforeEach(() => {
  state = pcState();
  sources = [source("tidal")];
  slow = new Set();
  calls = [];
  events = new Map();
  sessionStorage.clear();
  history.replaceState(null, "", "#/home");
  window.scrollTo = vi.fn() as never;
  // As a phone set to less motion: no animation has to be waited for.
  window.matchMedia = ((query: string) => ({
    matches: query.includes("reduced-motion"),
    addEventListener() {},
    removeEventListener() {},
  })) as never;
  vi.stubGlobal("fetch", async (path: string, init: RequestInit) => {
    const { method, params } = JSON.parse(String(init.body)) as (typeof calls)[number];
    calls.push({ method, params });
    if (slow.has(method)) await new Promise(() => {});
    const answer = answers[method];
    const result = path === "/api/rpc" && answer ? answer() : null;
    return { status: 200, json: async () => ({ ok: true, result }) };
  });
  // jsdom has no layout: a phone's screen, and the line at its lowest edge.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return this.classList.contains("dock") ? new DOMRect(0, 800, 384, 0) : new DOMRect(0, 0, 384, 800);
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal(
    "EventSource",
    class {
      addEventListener(name: string, fn: (event: { data: string }) => void) {
        events.set(name, fn);
      }
      close() {}
    },
  );
});

afterEach(async () => {
  cleanup();
  await settled();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function open(hash = "#/home") {
  history.replaceState(null, "", hash);
  const view = render(App);
  await screen.findByRole("navigation", { name: "Sections" });
  tell("snapshot", state);
  await settled();
  return view;
}

const tab = (name: string) => within(screen.getByRole("navigation", { name: "Sections" })).getByRole("link", { name });
const player = () => document.querySelector<HTMLElement>("section.player")!;

/// A tap by a finger. After a drag a click alone would be the drag's own.
const tap = async (node: Element) => {
  await fireEvent.pointerDown(node, { pointerId: 1, isPrimary: true });
  await fireEvent.pointerUp(node, { pointerId: 1, isPrimary: true });
  await fireEvent.click(node);
};

/// A finger that goes down `dy` from the middle of what `selector` finds.
async function pull(selector: string, dy: number) {
  const from = document.querySelector(selector)!;
  const send = (type: string, y: number) =>
    from.dispatchEvent(
      new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, isPrimary: true, clientX: 190, clientY: y }),
    );
  send("pointerdown", 100);
  for (let i = 1; i <= 8; i += 1) send("pointermove", 100 + (dy * i) / 8);
  send("pointerup", 100 + dy);
  await settled();
}

describe("the phone's shell", () => {
  it("has three tabs, and none of them is what plays", async () => {
    await open();
    const tabs = screen.getByRole("navigation", { name: "Sections" }).querySelectorAll("a");
    expect([...tabs].map((a) => a.getAttribute("aria-label"))).toEqual(["Home", "Explore", "Library"]);
    expect(tab("Home").getAttribute("aria-current")).toBe("page");
    expect(player().inert).toBe(true);
  });

  it("changes tab without a step of Back, and keeps the tab before it loaded", async () => {
    await open();
    await screen.findByText("For the evening");
    const steps = history.length;
    await fireEvent.click(tab("Library"));
    await waitFor(() => expect(location.hash).toBe("#/library"));
    expect(tab("Library").getAttribute("aria-current")).toBe("page");
    await fireEvent.click(tab("Home"));
    await waitFor(() => expect(location.hash).toBe("#/home"));
    expect(history.length).toBe(steps);
    expect(count("get_home")).toBe(1);
  });

  it("goes to the top only when the open tab is tapped again", async () => {
    await open();
    const smooth = () =>
      vi.mocked(window.scrollTo).mock.calls.filter(([to]) => (to as unknown as ScrollToOptions)?.top === 0).length;
    await fireEvent.click(tab("Library"));
    await waitFor(() => expect(location.hash).toBe("#/library"));
    expect(smooth()).toBe(0);
    await fireEvent.click(tab("Library"));
    expect(smooth()).toBe(1);
  });

  it("opens the player with a tap on the small one, and Back closes it", async () => {
    await open();
    await fireEvent.click(screen.getByRole("button", { name: "Open Now Playing" }));
    await waitFor(() => expect(player().inert).toBe(false));
    expect(player().querySelector<HTMLElement>(".pane")!.style.visibility).toBe("visible");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Close Now Playing" }));
    // The page under it can not be reached meanwhile.
    expect(document.querySelector("main")?.inert).toBe(true);
    history.back();
    await waitFor(() => expect(player().inert).toBe(true));
    expect(location.hash).toBe("#/home");
  });

  it("closes the player with a finger down from anywhere", async () => {
    Element.prototype.setPointerCapture ??= () => {};
    await open();
    for (const selector of [
      ".player header",
      ".player .titles h1",
      ".player .transport .play",
      ".player .turner",
      ".player .seek",
      ".player .next",
    ]) {
      await tap(screen.getByRole("button", { name: "Open Now Playing" }));
      await waitFor(() => expect(player().inert).toBe(false));
      await pull(selector, 500);
      expect([selector, player().inert]).toEqual([selector, true]);
    }
    for (const method of ["play_pause", "seek", "set_volume"]) expect(count(method)).toBe(0);
  });

  it("shows the queue inside the player, one step of Back over it", async () => {
    await open();
    await fireEvent.click(screen.getByRole("button", { name: "Open Now Playing" }));
    await fireEvent.click(await screen.findByRole("button", { name: "Up next: Song 3. Open the queue" }));
    await screen.findByRole("button", { name: "Remove Song 3" });
    history.back();
    await waitFor(() => expect(screen.queryByRole("button", { name: "Remove Song 3" })).toBeNull());
    expect(player().inert).toBe(false);
    await fireEvent.click(screen.getByRole("button", { name: "Close Now Playing" }));
    await waitFor(() => expect(player().inert).toBe(true));
  });

  it("opens an album over the tab, keeps the tab as it was, and closes with Escape", async () => {
    await open();
    const link = await screen.findByRole("link", { name: "Loud" });
    await fireEvent.click(link);
    await waitFor(() => expect(location.hash).toBe("#/album/5"));
    await screen.findByRole("heading", { level: 1, name: "Loud" });
    expect(tab("Home").getAttribute("aria-current")).toBe("page");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Back" }));
    await fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(location.hash).toBe("#/home"));
    expect(screen.queryByRole("heading", { level: 1, name: "Loud" })).toBeNull();
    expect(document.activeElement).toBe(link);
    expect(count("get_home")).toBe(1);
  });

  it("has the tapped title on the page before the PC has answered", async () => {
    slow.add("get_album");
    await open();
    await fireEvent.click(await screen.findByRole("link", { name: "Loud" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Loud" })).toBeTruthy();
  });

  it("puts a song next when a finger pulls it to the right, and takes it back", async () => {
    await open("#/album/5");
    await screen.findByText("First");
    stroke("[data-song] .main", [[60, 300], [90, 300], [150, 300], [200, 300]]);
    expect(await screen.findByText("1 track plays next")).toBeTruthy();
    expect(calls.find((call) => call.method === "queue_play_next")?.params).toMatchObject({ items: [{ track_id: "tidal:11" }] });
    // The tap at the end of the pull plays nothing.
    expect(count("play_page_items")).toBe(0);
    await tap(screen.getByRole("button", { name: "Undo" }));
    // Another track is after this one by now, so none is taken out.
    expect(await screen.findByText("That track is no longer next")).toBeTruthy();
    expect(count("queue_remove")).toBe(0);
  });

  it("leaves a song where it is for a short pull, and for one to the left", async () => {
    await open("#/album/5");
    await screen.findByText("First");
    stroke("[data-song] .main", [[60, 300], [90, 300], [100, 300], [100, 300], [100, 300], [100, 300]]);
    stroke("[data-song] .main", [[260, 300], [200, 300], [100, 300]]);
    await settled();
    expect(count("queue_play_next")).toBe(0);
  });

  it("opens a song's menu for a finger that rests on it", async () => {
    await open("#/album/5");
    await screen.findByText("First");
    const finger = stroke("[data-song] .main", [[60, 300]], { lift: false });
    const menu = await screen.findByRole("dialog", { name: "First" }, { timeout: 1500 });
    finger.lift();
    expect(within(menu).getByRole("button", { name: "Play next" })).toBeTruthy();
    expect(count("play_page_items")).toBe(0);
  });

  it("opens the Library from a bare address when the PC has no TIDAL", async () => {
    sources = [source("tidal", "signed_out"), source("local")];
    await open("/");
    await waitFor(() => expect(location.hash).toBe("#/library"));
    expect(tab("Library").getAttribute("aria-current")).toBe("page");
    // Home is still there to go to.
    await fireEvent.click(tab("Home"));
    expect(await screen.findByText("Mixes from your files")).toBeTruthy();
  });

  it("opens Home from a bare address otherwise, and always from its own", async () => {
    await open("/");
    expect(location.hash).toBe("#/home");
    cleanup();
    sources = [source("local")];
    await open("#/home");
    expect(location.hash).toBe("#/home");
  });

  it("brings the player along with the old address of the queue", async () => {
    await open("#/queue");
    await screen.findByRole("button", { name: "Remove Song 3" });
    expect(player().inert).toBe(false);
    history.back();
    await settled();
    history.back();
    await waitFor(() => expect(player().inert).toBe(true));
    expect(location.hash).toBe("#/home");
  });

  it("closes a sheet with Back, and with Escape only the sheet", async () => {
    await open();
    await fireEvent.click(screen.getByRole("button", { name: "Open Now Playing" }));
    await fireEvent.click(await screen.findByRole("button", { name: "More" }));
    await screen.findByRole("dialog");
    history.back();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(player().inert).toBe(false);
    await fireEvent.click(screen.getByRole("button", { name: "More" }));
    await screen.findByRole("dialog");
    await fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(player().inert).toBe(false);
  });

  it("shows the next track at once, before the PC says so", async () => {
    await open();
    await waitFor(() => expect(count("get_queue_page")).toBeGreaterThan(0));
    await settled();
    const small = () => screen.getByRole("button", { name: "Open Now Playing" }).textContent;
    expect(small()).toContain("Song 2");
    await fireEvent.click(document.querySelector<HTMLElement>(".small button[aria-label='Next']")!);
    expect(small()).toContain("Song 3");
    expect(count("next")).toBe(1);
  });

  it("loads the tabs again when the PC's sources changed", async () => {
    await open();
    await screen.findByText("For the evening");
    expect(count("get_home")).toBe(1);
    sources = [source("tidal"), source("local")];
    document.dispatchEvent(new Event("visibilitychange"));
    await waitFor(() => expect(count("get_home")).toBe(2));
    document.dispatchEvent(new Event("visibilitychange"));
    await settled();
    expect(count("get_home")).toBe(2);
  });

  it("has only the tabs at the bottom when nothing plays", async () => {
    state = pcState({ current: null, currentIndex: null, queueLen: 0 });
    await open();
    expect(screen.queryByRole("button", { name: "Open Now Playing" })).toBeNull();
    expect(tab("Explore")).toBeTruthy();
  });

  it("does not leave the pairing code in the address", async () => {
    await open("#p=abcdefghijklmnopqrstuvwx");
    expect(location.hash).toBe("#/home");
    expect(JSON.stringify(history.state)).not.toContain("abcdefgh");
  });
});
