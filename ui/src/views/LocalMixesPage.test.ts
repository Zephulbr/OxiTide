// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { createAnalysisStatus, type AnalysisStatusStore } from "../lib/analysisStatus.svelte";
import {
  LOCAL_ANALYSIS_CHANGED_EVENT,
  LOCAL_MIXES_CHANGED_EVENT,
  type AnalysisStatus,
  type LocalMixShelf,
  type SourceInfo,
} from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { ArtRef } from "../lib/refs";
import { settingsJump } from "../lib/settingsJump.svelte";
import { sources } from "../lib/sources.svelte";
import type { Toasts } from "../lib/toasts.svelte";
import { clearViewCache } from "../lib/viewCache";
import LocalMixes from "./LocalMixes.svelte";

const api = vi.hoisted(() => ({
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
      get: (target, name: string) => (name in target ? target[name] : async () => null),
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

const info = (key: string, state: SourceInfo["state"]) =>
  ({
    key,
    kind: key,
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
  }) as SourceInfo;

const mix = (kind: LocalMixShelf["kind"], id: string, over: Partial<LocalMixShelf> = {}): LocalMixShelf => ({
  id,
  kind,
  parts: {},
  track_count: 30,
  covers: [],
  artists: ["Kansas", "Slade"],
  ...over,
});

const SHELVES = [
  mix("on_repeat", "on_repeat"),
  mix("never_played", "never_played"),
  mix("decade", "decade:1990", { parts: { decade: 1990 } }),
  mix("decade", "decade:1970", { parts: { decade: 1970 }, artists: ["Bad Company"] }),
  mix("genre", "genre:hard rock", { parts: { genre: "Hard Rock" } }),
  mix("artist", "artist:k", { parts: { artist: { ref: "local:k", name: "Kansas" } }, covers: ["local:art-k" as ArtRef] }),
];

beforeAll(() => {
  globalThis.IntersectionObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
});
beforeEach(() => {
  vi.clearAllMocks();
  events.handlers.clear();
  analysis.store = createAnalysisStatus();
  clearViewCache();
  api.localMixes.mockResolvedValue(SHELVES);
  api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 7, needed: 7 });
  api.getConfig.mockResolvedValue({ local: { analysis: true, mixes_day_start_hour: 4 } });
  api.localAnalysisStatus.mockResolvedValue(progress());
  sources.apply([info("tidal", "ready"), info("local", "ready")]);
});
afterEach(() => {
  cleanup();
  sources.apply([]);
});

function mount() {
  const nav = { goto: vi.fn() } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
  render(LocalMixes, { nav, toasts: { show: vi.fn() } as unknown as Toasts });
  return nav;
}

const section = (heading: string) => screen.getByRole("heading", { level: 3, name: heading }).closest("section") as HTMLElement;
const titles = (root: HTMLElement, selector: string) =>
  [...root.querySelectorAll(selector)].map((node) => node.textContent?.trim());

describe("the Mixes page", () => {
  it("has every family of mixes under its own heading", async () => {
    mount();
    await screen.findByText("On repeat");
    expect(screen.getAllByRole("heading", { level: 3 }).map((node) => node.textContent)).toEqual([
      t("localMixes.forYou"),
      t("route.artists"),
      t("localMixes.decades"),
      t("localMixes.genres"),
    ]);
    // Oldest first, with the artists most of it is by.
    const decades = section(t("localMixes.decades"));
    expect(titles(decades, ".name")).toEqual(["1970s", "1990s"]);
    expect(within(decades).getByText("Bad Company")).toBeTruthy();
    expect(titles(section(t("localMixes.genres")), ".name")).toEqual(["Hard Rock"]);
    expect(await screen.findByText(/New picks every day at 4:00/)).toBeTruthy();
  });

  it("keeps a place for a mix the plays do not make yet, after the ones that are there", async () => {
    mount();
    await screen.findByText("On repeat");
    const forYou = section(t("localMixes.forYou"));
    expect(titles(forYou, ".title, .waiting .name")).toEqual(["On repeat", "Never played", "Recently added", "Rediscover"]);
    expect(within(forYou).getByText(t("localMixes.waiting.rediscover"))).toBeTruthy();
    expect(within(forYou).getByText(t("localMixes.forYouTidal"))).toBeTruthy();
  });

  it("does not speak of TIDAL while it is off", async () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    mount();
    await screen.findByText("On repeat");
    expect(screen.getByText(t("localMixes.forYouLocal"))).toBeTruthy();
    expect(screen.queryByText(/TIDAL/)).toBeNull();
  });

  it("opens a mix from its card, its tile and its artist, and plays one from the card", async () => {
    api.localMix.mockResolvedValue({
      mix: SHELVES[0],
      items: { items: [{ track: "local:t1", title: "S", artist: "A", duration_secs: 60, available: true }], total: 1 },
      reason: null,
    });
    const nav = mount();
    await fireEvent.click(await screen.findByRole("button", { name: "Open On repeat" }));
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "local-mix", id: "on_repeat" });
    await fireEvent.click(screen.getByRole("button", { name: "Hard Rock" }));
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "local-mix", id: "genre:hard rock" });
    await fireEvent.click(screen.getByRole("button", { name: "Open Kansas Mix" }));
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "local-mix", id: "artist:k" });
    await fireEvent.click(screen.getByRole("button", { name: "Play On repeat" }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
  });

  it("asks again when the mixes change", async () => {
    mount();
    await screen.findByText("On repeat");
    await waitFor(() => expect(events.handlers.has(LOCAL_MIXES_CHANGED_EVENT)).toBe(true));
    api.localMixes.mockResolvedValue([mix("genre", "genre:jazz", { parts: { genre: "Jazz" } })]);
    emit(LOCAL_MIXES_CHANGED_EVENT);
    expect(await screen.findByRole("button", { name: "Jazz" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Open On repeat" })).toBeNull();
  });
});

describe("its mixes by sound", () => {
  it("draws a flow as its wave and puts the song of a similar mix in front", async () => {
    const covers = ["local:a", "local:b", "local:c", "local:d"] as ArtRef[];
    api.localSoundMixes.mockResolvedValue({
      shelves: [
        mix("similar", "similar:t9", { parts: { track: { ref: "local:t9", title: "Blue in Green", artist: "B" } }, covers }),
        mix("flow", "flow:calm", { parts: { band: "calm" }, covers }),
      ],
      analysed: 7,
      needed: 7,
    });
    mount();
    await screen.findByText("Calm flow");
    const bySound = section(t("localMixes.bySound"));
    expect(bySound.querySelectorAll(".seed img, .seed .cover")).toHaveLength(3);
    expect(bySound.querySelector(".flow.calm svg")).toBeTruthy();
    expect(bySound.querySelectorAll(".flow .mini")).toHaveLength(3);
    expect(bySound.querySelector(".mosaic")).toBeNull();
  });

  it("explain themselves while the library is analysed, with the numbers the PC sends", async () => {
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1234, needed: 4321 });
    mount();
    expect(await screen.findByText("More mixes appear as your library is analysed: 1,234 of 4,321")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Open the setting" })).toBeNull();
  });

  it("with Analyse library off, say so and jump to that setting", async () => {
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 0, needed: 7 });
    api.getConfig.mockResolvedValue({ local: { analysis: false, mixes_day_start_hour: 4 } });
    const nav = mount();
    await screen.findByText(/Mixes by sound need your library to be analysed/);
    await fireEvent.click(screen.getByRole("button", { name: "Open the setting" }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(settingsJump.take()).toBe("local-analysis");
  });

  it("change from the counting line when the last track is done, and back when a drive's tracks wait", async () => {
    const NEEDS = "Mixes by sound need at least 4,321 analysed tracks. Your library has 1,234.";
    api.localSoundMixes.mockResolvedValue({ shelves: [], analysed: 1234, needed: 4321 });
    mount();
    await screen.findByText(/1,234 of 4,321/);
    await waitFor(() => expect(events.handlers.get(LOCAL_ANALYSIS_CHANGED_EVENT)?.size).toBe(2));
    emit(LOCAL_ANALYSIS_CHANGED_EVENT, progress({ analysed: 1234, failed: 6, total: 1240, running: false }));
    expect(await screen.findByText(NEEDS)).toBeTruthy();
    emit(LOCAL_ANALYSIS_CHANGED_EVENT, progress({ analysed: 1234, total: 1300, away: 60, running: false }));
    expect(await screen.findByText(/1,234 of 4,321/)).toBeTruthy();
    expect(screen.queryByText(NEEDS)).toBeNull();
  });
});

describe("the Mixes page with nothing to show", () => {
  it("invites setting Local up while it has no folders, and asks it for nothing", async () => {
    sources.apply([info("tidal", "ready"), info("local", "needs_setup")]);
    const nav = mount();
    expect(await screen.findByText(t("localMixes.off"))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("nav.local.setUp") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(api.localMixes).not.toHaveBeenCalled();
  });

  it("says mixes appear as the library grows", async () => {
    api.localMixes.mockResolvedValue([]);
    mount();
    expect(await screen.findByText(t("home.localEmpty"))).toBeTruthy();
    expect(screen.queryByRole("heading", { level: 3 })).toBeNull();
  });

  it("shows a failed read with Retry, and the mixes once it works", async () => {
    api.localMixes.mockRejectedValueOnce(new Error("the library is still opening"));
    mount();
    expect(await screen.findByText(/still opening/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("common.retry") }));
    expect(await screen.findByText("On repeat")).toBeTruthy();
  });
});
