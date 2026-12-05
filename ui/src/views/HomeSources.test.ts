// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { AnalysisStatus, LocalMixShelf, PageSection, SourceInfo } from "../lib/api";
import { LOCAL_ANALYSIS_CHANGED_EVENT, LOCAL_MIXES_CHANGED_EVENT } from "../lib/api";
import { createAnalysisStatus, type AnalysisStatusStore } from "../lib/analysisStatus.svelte";
import { forgetMixOrders, rememberMixOrder } from "../lib/mixOrder";
import type { Nav } from "../lib/nav.svelte";
import { settingsJump, TIDAL_SIGN_IN_ROW } from "../lib/settingsJump.svelte";
import { sources } from "../lib/sources.svelte";
import type { Toasts } from "../lib/toasts.svelte";
import { fakePlayer } from "../lib/test/fakes";
import { clearViewCache } from "../lib/viewCache";
import Home from "./Home.svelte";

const api = vi.hoisted(() => ({
  getHome: vi.fn(),
  getForYou: vi.fn(),
  getUserPlaylists: vi.fn(),
  getFavoriteMixes: vi.fn(),
  getFeed: vi.fn(),
  getHistoryPage: vi.fn(),
  localMixes: vi.fn(),
  localSoundMixes: vi.fn(),
  getConfig: vi.fn(),
  localMix: vi.fn(),
  localAnalysisStatus: vi.fn(),
  playTracks: vi.fn(),
}));
type Handler = (event: { payload: unknown }) => void;
const events = vi.hoisted(() => ({ handlers: new Map<string, Set<Handler>>() }));
/// The app has one analysis status for its whole run; each test gets its own.
const analysis = vi.hoisted(() => ({ store: null as AnalysisStatusStore | null }));

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: new Proxy(api as Record<string, unknown>, {
      get: (target, name: string) => (name in target ? target[name] : async () => []),
    }),
  };
});

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: Handler) => {
    const set = events.handlers.get(name) ?? new Set<Handler>();
    events.handlers.set(name, set.add(handler));
    return () => set.delete(handler);
  }),
}));

vi.mock("../lib/analysisStatus.svelte", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/analysisStatus.svelte")>()),
  analysisStatus: {
    get status() {
      return analysis.store?.status ?? null;
    },
    start: () => analysis.store?.start(),
  },
}));

/// A library of 10,000 tracks with work to do.
const progress = (patch: Partial<AnalysisStatus> = {}): AnalysisStatus => ({
  analysed: 1,
  failed: 0,
  total: 10_000,
  away: 0,
  missing: 0,
  running: true,
  paused_reason: null,
  ...patch,
});

function emit(name: string, payload: unknown = progress()) {
  events.handlers.get(name)?.forEach((handler) => handler({ payload }));
}

beforeAll(() => {
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => void store.set(k, v),
    removeItem: (k: string) => void store.delete(k),
  });
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  globalThis.IntersectionObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
  Element.prototype.animate ??= function () {
    return { cancel() {}, finish() {}, finished: Promise.resolve(), playState: "finished" } as unknown as Animation;
  };
});

function info(key: string, state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
  };
}

function shelf(kind: LocalMixShelf["kind"], id: string, parts: LocalMixShelf["parts"] = {}): LocalMixShelf {
  return { id, kind, parts, track_count: 30, covers: [] };
}

const SHELVES = [
  shelf("recent", "recent"),
  shelf("on_repeat", "on_repeat"),
  shelf("rediscover", "rediscover"),
  shelf("decade", "decade:1990", { decade: 1990 }),
];

function row(title: string, kind: string, type: string, id: string): PageSection {
  return {
    title,
    kind,
    items: [1, 2].map((n) => ({ id: `${id}${n}`, title: `${title} ${n}`, subtitle: "S", item_type: type, artwork: null })),
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  events.handlers.clear();
  analysis.store = createAnalysisStatus();
  api.localAnalysisStatus.mockResolvedValue(progress());
  clearViewCache();
  api.localMixes.mockResolvedValue(SHELVES);
  api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 7, needed: 7 });
  api.getConfig.mockResolvedValue({ local: { analysis: true } });
  api.getHome.mockResolvedValue([
    row("Your mix list", "MIX_LIST", "MIX", "hm"),
    row("Editorial picks", "ALBUM_LIST", "ALBUM", "ea"),
  ]);
  api.getForYou.mockResolvedValue([row("Mixes", "MIX_LIST", "MIX", "fy")]);
  api.getUserPlaylists.mockResolvedValue([]);
  api.getFavoriteMixes.mockResolvedValue([]);
  api.getFeed.mockResolvedValue([]);
  api.getHistoryPage.mockResolvedValue({ items: [], total: 0 });
});
afterEach(cleanup);

function nav() {
  return { goto: vi.fn() } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
}

function mount(props: { tidalSignedIn?: boolean; nav?: Nav } = {}) {
  const n = props.nav ?? nav();
  render(Home, {
    nav: n,
    player: fakePlayer(),
    toasts: { show: vi.fn() } as unknown as Toasts,
    tidalSignedIn: props.tidalSignedIn ?? true,
  });
  return n as Nav & { goto: ReturnType<typeof vi.fn> };
}

/// Whether `a` comes before `b` in the page.
function before(a: HTMLElement, b: HTMLElement): boolean {
  return Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
}

describe("Home with Local and TIDAL both live", () => {
  it("orders Local's fresh shelves, TIDAL's personal rows, Local's other shelves, then TIDAL's editorial rows", async () => {
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    mount();
    const fresh = await screen.findByText("Fresh from your library");
    const personal = await screen.findByText("Made for you");
    const homePersonal = await screen.findByText("Your mix list");
    const more = await screen.findByText("More from your library");
    const from = await screen.findByText("From TIDAL");
    const editorial = await screen.findByText("Editorial picks");
    const order = [fresh, personal, homePersonal, more, from, editorial];
    for (let i = 1; i < order.length; i++) {
      expect(before(order[i - 1], order[i]), `${order[i - 1].textContent} before ${order[i].textContent}`).toBe(true);
    }
    // The cards are worded from the shelves' kinds.
    expect(screen.getByText("Recently added")).toBeTruthy();
    expect(screen.getByText("On repeat")).toBeTruthy();
    expect(screen.getByText("The 1990s")).toBeTruthy();
  });

  it("does not show the same mix twice when TIDAL's home repeats Made for you", async () => {
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    api.getHome.mockResolvedValue([row("Your mix list", "MIX_LIST", "MIX", "fy")]);
    mount();
    await screen.findByText("Made for you");
    await waitFor(() => expect(api.getHome).toHaveBeenCalled());
    expect(screen.queryByText("Your mix list")).toBeNull();
  });

  it("opens a mix from its card and plays one from its play button", async () => {
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    api.localMix.mockResolvedValue({
      mix: SHELVES[0],
      items: { items: [{ track: "local:t1", title: "Song", artist: "A", duration_secs: 60, available: true }], total: 1 },
    });
    const n = mount();
    await fireEvent.click(await screen.findByRole("button", { name: "Open Recently added" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "local-mix", id: "recent" });
    await fireEvent.click(screen.getByRole("button", { name: "Play Recently added" }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    expect(api.localMix).toHaveBeenCalledWith("recent", { offset: 0, limit: 200 });
    const [items] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1"]);
  });
});

describe("Home with TIDAL signed out", () => {
  it("shows Local's shelves and one compact invitation, and asks TIDAL for nothing", async () => {
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    const n = mount({ tidalSignedIn: false });
    await screen.findByText("Fresh from your library");
    expect(screen.getByText("More from your library")).toBeTruthy();
    expect(screen.getByText(/TIDAL is signed out/)).toBeTruthy();
    expect(screen.queryByText("From TIDAL")).toBeNull();
    for (const call of [api.getHome, api.getForYou, api.getUserPlaylists, api.getFeed, api.getHistoryPage]) {
      expect(call).not.toHaveBeenCalled();
    }
    await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "settings" });
    // Settings opens scrolled to TIDAL's sign-in form, which takes focus.
    expect(settingsJump.take()).toBe(TIDAL_SIGN_IN_ROW);
    // Beside Local's shelves the invitation stays a compact row, not the panel.
    expect(screen.queryByRole("region", { name: "Sign in to TIDAL" })).toBeNull();
  });

  it("with TIDAL the only source, the invitation is a centred panel that leads to the sign-in form", async () => {
    sources.apply([info("tidal", "ready")]);
    const n = mount({ tidalSignedIn: false });
    const panel = await screen.findByRole("region", { name: "Sign in to TIDAL" });
    expect(panel.textContent).toMatch(/TIDAL is signed out/);
    expect(screen.queryByText("From TIDAL")).toBeNull();
    for (const call of [api.getHome, api.getForYou, api.getUserPlaylists, api.getFeed, api.getHistoryPage]) {
      expect(call).not.toHaveBeenCalled();
    }
    await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(settingsJump.take()).toBe(TIDAL_SIGN_IN_ROW);
  });
});

describe("Home with TIDAL off", () => {
  it("shows Local's shelves alone: no invitation, no TIDAL request", async () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    mount();
    await screen.findByText("Fresh from your library");
    expect(screen.queryByText(/TIDAL is signed out/)).toBeNull();
    expect(screen.queryByText("From TIDAL")).toBeNull();
    expect(api.getHome).not.toHaveBeenCalled();
    expect(api.getForYou).not.toHaveBeenCalled();
  });
});

describe("Home with Local off or not set up", () => {
  it("is TIDAL's Home as before: no Local shelf, and Local is not asked", async () => {
    sources.apply([info("tidal", "ready"), info("local", "needs_setup")]);
    mount();
    await screen.findByText("From TIDAL");
    expect(screen.getByText("Made for you")).toBeTruthy();
    expect(screen.queryByText("Fresh from your library")).toBeNull();
    expect(screen.queryByText(/Mixes appear here/)).toBeNull();
    expect(api.localMixes).not.toHaveBeenCalled();
    expect(api.localSoundMixes).not.toHaveBeenCalled();
  });
});

describe("Home's mixes by sound", () => {
  const SOUND = [
    shelf("similar", "similar:t9", { track: { ref: "local:t9", title: "Blue in Green", artist: "Band" } }),
    shelf("flow", "flow:calm", { band: "calm" }),
    shelf("flow", "flow:lively", { band: "lively" }),
  ];
  const localOnly = () => sources.apply([info("tidal", "disabled"), info("local", "ready")]);
  const withTidal = () => sources.apply([info("tidal", "ready"), info("local", "ready")]);

  it("has its own headed row after Local's other shelves and before TIDAL's editorial rows", async () => {
    withTidal();
    api.localSoundMixes.mockResolvedValue({ shelves: SOUND, analysed: 7, needed: 7 });
    api.localMix.mockResolvedValue({
      mix: SOUND[0],
      items: { items: [{ track: "local:t9", title: "S", artist: "A", duration_secs: 60, available: true }], total: 1 },
      reason: null,
    });
    const n = mount();
    const more = await screen.findByText("More from your library");
    const heading = await screen.findByText("Mixes by sound");
    const editorial = await screen.findByText("From TIDAL");
    expect(before(more, heading)).toBe(true);
    expect(before(heading, editorial)).toBe(true);
    const titles = ["Similar to Blue in Green", "Calm flow", "Lively flow"].map((title) => screen.getByText(title));
    expect(before(heading, titles[0])).toBe(true);
    expect(before(titles[0], titles[1])).toBe(true);
    expect(before(titles[1], titles[2])).toBe(true);
    expect(before(titles[2], editorial)).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "Open Similar to Blue in Green" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "local-mix", id: "similar:t9" });
    await fireEvent.click(screen.getByRole("button", { name: "Play Calm flow" }));
    await waitFor(() => expect(api.localMix).toHaveBeenCalledWith("flow:calm", { offset: 0, limit: 200 }));
  });

  it("plays a card in the order chosen on its mix's page, and a similar card as it is", async () => {
    forgetMixOrders();
    // As the pages remember a choice. A similar mix has no choice to make.
    rememberMixOrder("decade:1990", "flow");
    rememberMixOrder("similar:t9", "flow");
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: SOUND, analysed: 7, needed: 7 });
    api.localMix.mockResolvedValue({
      mix: SHELVES[0],
      items: { items: [{ track: "local:t1", title: "S", artist: "A", duration_secs: 60, available: true }], total: 1 },
      reason: null,
    });
    mount();
    const range = { offset: 0, limit: 200 };
    await fireEvent.click(await screen.findByRole("button", { name: "Play The 1990s" }));
    await waitFor(() => expect(api.localMix).toHaveBeenLastCalledWith("decade:1990", range, "flow"));
    await fireEvent.click(screen.getByRole("button", { name: "Play Recently added" }));
    const lastCall = () => api.localMix.mock.calls[api.localMix.mock.calls.length - 1];
    await waitFor(() => expect(api.localMix).toHaveBeenLastCalledWith("recent", range));
    expect(lastCall()).toHaveLength(2);
    await fireEvent.click(await screen.findByRole("button", { name: "Play Similar to Blue in Green" }));
    await waitFor(() => expect(api.localMix).toHaveBeenLastCalledWith("similar:t9", range));
    expect(lastCall()).toHaveLength(2);
    forgetMixOrders();
  });

  it("explains itself while the library is analysed, with the numbers the PC sends", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1234, needed: 4321 });
    mount();
    expect(
      await screen.findByText("More mixes appear as your library is analysed: 1,234 of 4,321"),
    ).toBeTruthy();
    expect(screen.queryByText("Mixes by sound")).toBeNull();
    expect(screen.queryByRole("button", { name: "Open the setting" })).toBeNull();
  });

  it("with Analyse library off, says so and jumps to that setting", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 0, needed: 7 });
    api.getConfig.mockResolvedValue({ local: { analysis: false } });
    const n = mount();
    await screen.findByText(/Mixes by sound need your library to be analysed/);
    expect(screen.queryByText(/appear as your library is analysed/)).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Open the setting" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(settingsJump.take()).toBe("local-analysis");
  });

  it("says nothing once enough is analysed and there is still no sound mix", async () => {
    localOnly();
    api.getConfig.mockResolvedValue({ local: { analysis: false } });
    mount();
    await screen.findByText("Fresh from your library");
    await waitFor(() => expect(api.getConfig).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.queryByText(/analysed/)).toBeNull();
    expect(screen.queryByText("Mixes by sound")).toBeNull();
  });

  it("re-reads on local_analysis_changed, at most once in five seconds", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1, needed: 7 });
    mount();
    await screen.findByText(/1 of 7/);
    await waitFor(() => expect(events.handlers.has(LOCAL_ANALYSIS_CHANGED_EVENT)).toBe(true));
    expect(api.localSoundMixes).toHaveBeenCalledTimes(1);

    vi.useFakeTimers();
    try {
      // The first read was just made, so events wait out the interval and then share one read.
      api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 5, needed: 7 });
      for (let i = 0; i < 4; i++) emit(LOCAL_ANALYSIS_CHANGED_EVENT);
      await vi.advanceTimersByTimeAsync(5000);
      expect(api.localSoundMixes).toHaveBeenCalledTimes(2);
      expect(screen.getByText(/5 of 7/)).toBeTruthy();

      api.localSoundMixes.mockResolvedValue({ shelves: SOUND, analysed: 7, needed: 7 });
      emit(LOCAL_ANALYSIS_CHANGED_EVENT);
      await vi.advanceTimersByTimeAsync(4000);
      expect(api.localSoundMixes).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(1000);
      expect(api.localSoundMixes).toHaveBeenCalledTimes(3);
      expect(screen.getByText("Mixes by sound")).toBeTruthy();
      expect(screen.queryByText(/of 7/)).toBeNull();

      // No polling.
      await vi.advanceTimersByTimeAsync(60_000);
      expect(api.localSoundMixes).toHaveBeenCalledTimes(3);
      // The analysis does not change the rule shelves.
      expect(api.localMixes).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("re-reads at once on local_mixes_changed", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1, needed: 7 });
    mount();
    await screen.findByText(/1 of 7/);
    await waitFor(() => expect(events.handlers.has(LOCAL_MIXES_CHANGED_EVENT)).toBe(true));
    api.localSoundMixes.mockResolvedValue({ shelves: [SOUND[1]], analysed: 7, needed: 7 });
    emit(LOCAL_MIXES_CHANGED_EVENT);
    await screen.findByText("Calm flow");
    expect(api.localSoundMixes).toHaveBeenCalledTimes(2);
  });

  const NEEDS = "Mixes by sound need at least 4,321 analysed tracks. Your library has 1,234.";
  /// Everything analysed or failed, short of the 4,321 the PC asks for.
  const finished = progress({ analysed: 1234, failed: 6, total: 1240, running: false });

  it("says what the mixes need once the library has nothing left to analyse", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1234, needed: 4321 });
    api.localAnalysisStatus.mockResolvedValue(finished);
    mount();
    expect(await screen.findByText(NEEDS)).toBeTruthy();
    expect(screen.queryByText(/appear as your library is analysed/)).toBeNull();
  });

  it("changes from the counting line when the last track is done, and back when a drive's tracks wait", async () => {
    localOnly();
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1234, needed: 4321 });
    mount();
    await screen.findByText(/1,234 of 4,321/);
    await waitFor(() => expect(events.handlers.get(LOCAL_ANALYSIS_CHANGED_EVENT)?.size).toBe(2));
    emit(LOCAL_ANALYSIS_CHANGED_EVENT, finished);
    expect(await screen.findByText(NEEDS)).toBeTruthy();
    expect(screen.queryByText(/1,234 of 4,321/)).toBeNull();
    emit(LOCAL_ANALYSIS_CHANGED_EVENT, progress({ analysed: 1234, total: 1300, away: 60, running: false }));
    expect(await screen.findByText(/1,234 of 4,321/)).toBeTruthy();
    expect(screen.queryByText(NEEDS)).toBeNull();
  });
});

describe("Home with Local on and no shelf yet", () => {
  it("says mixes appear as the library grows, and links to the Local albums", async () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    api.localMixes.mockResolvedValue([]);
    const n = mount();
    await screen.findByText("Mixes appear here as your library grows and you play it.");
    await fireEvent.click(screen.getByRole("button", { name: "Browse your albums" }));
    expect(n.goto).toHaveBeenCalledWith({ name: "local-albums" });
  });

  it("does not say it while the shelves have failed to load", async () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    api.localMixes.mockRejectedValue("the library is still opening");
    mount();
    await waitFor(() => expect(api.localMixes).toHaveBeenCalled());
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
    expect(screen.queryByText(/Mixes appear here/)).toBeNull();
  });
});

describe("Home before the source list answers", () => {
  /// Lets the mount's effects and any synchronous reveal run.
  const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

  it("asks TIDAL for nothing when the list then says TIDAL is off, though a session is held", async () => {
    sources.apply([]);
    mount({ tidalSignedIn: true });
    await settle();
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    await screen.findByText("Fresh from your library");
    for (const call of [api.getHome, api.getForYou, api.getUserPlaylists, api.getFeed, api.getHistoryPage]) {
      expect(call).not.toHaveBeenCalled();
    }
  });

  it("asks each TIDAL source once when the list then says both sources are on", async () => {
    sources.apply([]);
    mount();
    await settle();
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    await screen.findByText("From TIDAL");
    await screen.findByText("Fresh from your library");
    for (const call of [api.getHome, api.getForYou, api.getUserPlaylists, api.getFeed, api.getHistoryPage, api.localMixes]) {
      expect(call).toHaveBeenCalledTimes(1);
    }
  });

  it("keeps its spinner until the list answers, so no block shows and then gives way to it", async () => {
    sources.apply([]);
    mount({ tidalSignedIn: false });
    await settle();
    expect(screen.queryByText(/TIDAL is signed out/)).toBeNull();
    expect(screen.getByRole("status")).toBeTruthy();
    sources.apply([info("tidal", "ready"), info("local", "ready")]);
    await screen.findByText("Fresh from your library");
    expect(screen.getByText(/TIDAL is signed out/)).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
  });
});

describe("Home follows local_mixes_changed", () => {
  it("asks for the shelves again and shows the new ones, without polling", async () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    api.localMixes.mockResolvedValue([SHELVES[0]]);
    mount();
    await screen.findByText("Fresh from your library");
    expect(screen.queryByText("On repeat")).toBeNull();
    await waitFor(() => expect(events.handlers.has(LOCAL_MIXES_CHANGED_EVENT)).toBe(true));
    const calls = api.localMixes.mock.calls.length;

    api.localMixes.mockResolvedValue([SHELVES[0], SHELVES[1]]);
    emit(LOCAL_MIXES_CHANGED_EVENT);
    await screen.findByText("On repeat");
    expect(api.localMixes.mock.calls.length).toBe(calls + 1);
  });
});
