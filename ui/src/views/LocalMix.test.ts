// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import {
  LOCAL_ANALYSIS_CHANGED_EVENT,
  LOCAL_MIXES_CHANGED_EVENT,
  type LocalMixPage,
  type LocalMixShelf,
  type TrackSummary,
} from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Favorites } from "../lib/favorites.svelte";
import { forgetMixOrders } from "../lib/mixOrder";
import type { Nav } from "../lib/nav.svelte";
import type { PlaylistActions } from "../lib/playlists.svelte";
import { settingsJump } from "../lib/settingsJump.svelte";
import { fakePlayer } from "../lib/test/fakes";
import { load as loadCached, peek } from "../lib/viewCache";
import { localMixesSource } from "../lib/viewData";
import LocalMix from "./LocalMix.svelte";

const api = vi.hoisted(() => ({
  localMix: vi.fn(),
  localMixes: vi.fn(),
  playTracks: vi.fn(),
}));

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: new Proxy(api as Record<string, unknown>, {
      get: (target, name: string) => (name in target ? target[name] : async () => []),
    }),
  };
});

type Handler = (event: { payload: unknown }) => void;
const events = vi.hoisted(() => ({ handlers: new Map<string, Set<Handler>>() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: Handler) => {
    const set = events.handlers.get(name) ?? new Set<Handler>();
    events.handlers.set(name, set.add(handler));
    return () => set.delete(handler);
  }),
}));
const emit = (name: string) => events.handlers.get(name)?.forEach((handler) => handler({ payload: null }));

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.animate ??= function () {
    return { cancel() {}, finish() {}, finished: Promise.resolve(), playState: "finished" } as unknown as Animation;
  };
});

beforeEach(() => {
  vi.clearAllMocks();
  events.handlers.clear();
  forgetMixOrders();
});
afterEach(cleanup);

const track = (n: number, available = true): TrackSummary => ({
  track: `local:t${n}`,
  title: `Song ${n}`,
  artist: "Artist",
  duration_secs: 60,
  available,
});

function header(patch: Partial<LocalMixShelf> = {}): LocalMixShelf {
  return { id: "genre:jazz", kind: "genre", parts: { genre: "Jazz" }, track_count: 3, covers: [], artists: [], ...patch };
}

function page(rows: TrackSummary[], total: number, patch: Partial<LocalMixShelf> = {}): LocalMixPage {
  return { mix: header(patch), items: { items: rows, total }, reason: null };
}

function fakeNav() {
  return { goto: vi.fn(), route: { name: "local-mix", id: "genre:jazz" } } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
  };
}

function fakeFavorites(): Favorites {
  return {
    hydrated: true,
    trackRevision: 0,
    hydrate: vi.fn(),
    hasTrack: vi.fn(() => false),
    hasAlbum: vi.fn(() => false),
    hasArtist: vi.fn(() => false),
    pendingRemovalsToDrop: vi.fn(() => []),
    toggleTrack: vi.fn(async () => true),
    toggleAlbum: vi.fn(async () => true),
    toggleArtist: vi.fn(async () => true),
    applyExternal: vi.fn(),
    reset: vi.fn(),
  } as unknown as Favorites;
}

const toasts = { show: vi.fn(), toasts: [] } as never;

function fakeActions() {
  return { openCreateOxitide: vi.fn(), openPicker: vi.fn() } as unknown as PlaylistActions & {
    openCreateOxitide: ReturnType<typeof vi.fn>;
  };
}

function mount(props: { id?: string; playlistActions?: PlaylistActions; nav?: Nav } = {}) {
  const nav = props.nav ?? fakeNav();
  const playlistActions = props.playlistActions ?? fakeActions();
  render(LocalMix, {
    id: props.id ?? "genre:jazz",
    nav,
    player: fakePlayer(),
    favorites: fakeFavorites(),
    toasts,
    playlistActions,
  });
  return { nav, playlistActions };
}

describe("the mix page", () => {
  it("loads every page of the mix and words its header from the mix's kind and parts", async () => {
    api.localMix.mockImplementation(async (_id: string, p: { offset: number }) =>
      p.offset === 0 ? page([track(1), track(2)], 3) : page([track(3)], 3),
    );
    mount();
    await waitFor(() => expect(screen.getByText("Song 3")).toBeTruthy());
    expect(api.localMix.mock.calls.map((call) => call[1])).toEqual([
      { offset: 0, limit: 200 },
      { offset: 2, limit: 200 },
    ]);
    expect(api.localMix.mock.calls[0][0]).toBe("genre:jazz");
    expect(screen.getByRole("heading", { name: "Jazz mix" })).toBeTruthy();
    expect(screen.getByText("3 tracks")).toBeTruthy();
    expect(screen.getByText("Song 1")).toBeTruthy();
  });

  it("plays the rows in the mix's order without the unavailable one, and shuffles from Shuffle", async () => {
    api.localMix.mockResolvedValue(page([track(1), track(2, false), track(3)], 3));
    mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    // The header's own buttons: rows have a Play button of their own too.
    await fireEvent.click(document.querySelector(".btn-play") as HTMLElement);
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    const [items, start, shuffle] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start).toBe(0);
    expect(shuffle).toBe(false);

    await fireEvent.click(document.querySelector(".btn-shuffle") as HTMLElement);
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(2));
    expect(api.playTracks.mock.calls[1][2]).toBe(true);
  });

  it("dims a track whose drive is away, as the Local lists do", async () => {
    api.localMix.mockResolvedValue(page([track(1), track(2, false)], 2));
    mount();
    await waitFor(() => expect(screen.getByText("Song 2")).toBeTruthy());
    expect(screen.getByText(t("local.unavailable"))).toBeTruthy();
    expect(screen.getByText("Song 2").closest("tr")?.classList.contains("unavailable")).toBe(true);
    expect(screen.getByText("Song 1").closest("tr")?.classList.contains("unavailable")).toBe(false);
  });

  it("opens the create dialog with the mix's title and every row in the mix's order", async () => {
    api.localMix.mockResolvedValue(page([track(1), track(2, false), track(3)], 3));
    const { playlistActions } = mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: t("local.mix.saveAsPlaylist") }));
    const actions = playlistActions as unknown as { openCreateOxitide: ReturnType<typeof vi.fn> };
    expect(actions.openCreateOxitide).toHaveBeenCalledTimes(1);
    const [rows, options] = actions.openCreateOxitide.mock.calls[0];
    expect(rows.map((row: { track: string }) => row.track)).toEqual(["local:t1", "local:t2", "local:t3"]);
    expect(options).toEqual({ name: "Jazz mix" });
  });

  it("offers no Save as playlist without playlist actions", async () => {
    api.localMix.mockResolvedValue(page([track(1)], 1));
    render(LocalMix, {
      id: "recent",
      nav: fakeNav(),
      player: fakePlayer(),
      favorites: fakeFavorites(),
      toasts,
    });
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(screen.queryByRole("button", { name: t("local.mix.saveAsPlaylist") })).toBeNull();
  });
});

describe("a mix that is gone", () => {
  it("says so with a way back to Home, and asks the shelves again, instead of showing an error", async () => {
    // Home's shelves are cached with this mix still in them.
    api.localMixes.mockResolvedValue([header()]);
    await loadCached(localMixesSource(), () => {});
    expect(peek(localMixesSource())).toBeDefined();

    api.localMix.mockRejectedValue("that mix is not in the library any more");
    const { nav } = mount();
    await waitFor(() => expect(screen.getByText(t("local.mix.gone"))).toBeTruthy());
    expect(screen.queryByText(/not in the library any more/)).toBeNull();
    expect(peek(localMixesSource())).toBeUndefined();
    await fireEvent.click(screen.getByRole("button", { name: t("local.mix.backHome") }));
    expect((nav as unknown as { goto: ReturnType<typeof vi.fn> }).goto).toHaveBeenCalledWith({ name: "home" });
    // One request, not a loop.
    expect(api.localMix).toHaveBeenCalledTimes(1);
  });

  it("treats an artist's mix with no tracks as gone, not as an empty table", async () => {
    api.localMix.mockResolvedValue(page([], 0, { id: "artist:7", kind: "artist", track_count: 0 }));
    mount({ id: "artist:7" });
    await waitFor(() => expect(screen.getByText(t("local.mix.gone"))).toBeTruthy());
  });

  it("shows any other failure as an error with a retry", async () => {
    api.localMix.mockRejectedValueOnce("the library is still opening").mockResolvedValue(page([track(1)], 1));
    mount();
    await waitFor(() => expect(screen.getByText(t("local.error.opening"))).toBeTruthy());
    expect(screen.queryByText(t("local.mix.gone"))).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: /retry/i }));
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
  });

  it("says a similar mix whose seed left the library is gone", async () => {
    api.localMix.mockRejectedValue("that mix is not in the library any more");
    mount({ id: "similar:t9" });
    await waitFor(() => expect(screen.getByText(t("local.mix.gone"))).toBeTruthy());
  });
});

describe("a similar mix that cannot be made", () => {
  const seed = { ref: "local:t9", title: "Blue in Green", artist: "Band" } as const;
  const empty = (reason: LocalMixPage["reason"]): LocalMixPage => ({
    mix: header({ id: "similar:t9", kind: "similar", parts: { track: seed }, track_count: 0 }),
    items: { items: [], total: 0 },
    reason,
  });

  it.each([
    ["seed_not_analysed", "This track hasn't been analysed yet. Its mix appears once it has."],
    ["analysis_off", "This track hasn't been analysed yet. Turn on “Analyse library”, and its mix appears once it has."],
    ["too_few", "Not enough tracks sound like this one yet."],
  ] as const)("keeps its header and says why: %s", async (reason, message) => {
    api.localMix.mockResolvedValue(empty(reason));
    const { nav } = mount({ id: "similar:t9" });
    expect(await screen.findByText(message)).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Similar to Blue in Green" })).toBeTruthy();
    expect(screen.queryByText(t("local.mix.gone"))).toBeNull();
    expect(screen.queryByText("0 tracks")).toBeNull();
    expect((document.querySelector(".btn-play") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: t("local.mix.saveAsPlaylist") }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(screen.queryByRole("radiogroup", { name: "Track order" })).toBeNull();
    const jump = screen.queryByRole("button", { name: "Open the setting" });
    if (reason !== "analysis_off") {
      expect(jump).toBeNull();
      return;
    }
    await fireEvent.click(jump as HTMLElement);
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(settingsJump.take()).toBe("local-analysis");
  });
});

describe("an empty sound mix as the library is analysed", () => {
  const seed = { ref: "local:t9", title: "Blue in Green", artist: "Band" } as const;
  const similar = { id: "similar:t9", kind: "similar", parts: { track: seed } } as const;
  const empty = (reason: LocalMixPage["reason"] = "seed_not_analysed"): LocalMixPage => ({
    mix: header({ ...similar, track_count: 0 }),
    items: { items: [], total: 0 },
    reason,
  });
  const filled = (...rows: TrackSummary[]) => page(rows, rows.length, { ...similar, track_count: rows.length });
  const WAITING = "This track hasn't been analysed yet. Its mix appears once it has.";
  const TOO_FEW = "Not enough tracks sound like this one yet.";
  const listeners = () =>
    [LOCAL_ANALYSIS_CHANGED_EVENT, LOCAL_MIXES_CHANGED_EVENT].map((name) => events.handlers.get(name)?.size ?? 0);

  /// The page, mounted and past the read it makes once it listens. Fake timers from here.
  async function waitingPage() {
    api.localMix.mockResolvedValue(empty());
    mount({ id: "similar:t9" });
    await screen.findByText(WAITING);
    await waitFor(() => expect(api.localMix).toHaveBeenCalledTimes(2));
    expect(listeners()).toEqual([1, 1]);
    vi.useFakeTimers();
  }
  afterEach(() => vi.useRealTimers());

  it("reads again for either event, one read in five seconds, keeping the last event", async () => {
    await waitingPage();
    for (let i = 0; i < 3; i++) emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    emit(LOCAL_MIXES_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(4000);
    expect(api.localMix).toHaveBeenCalledTimes(2);
    api.localMix.mockResolvedValue(empty("too_few"));
    await vi.advanceTimersByTimeAsync(1000);
    expect(api.localMix).toHaveBeenCalledTimes(3);
    // The same plain call, and the new reason shows.
    expect(api.localMix.mock.calls[2]).toEqual(["similar:t9", { offset: 0, limit: 200 }]);
    expect(screen.getByText(TOO_FEW)).toBeTruthy();

    emit(LOCAL_MIXES_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(5000);
    expect(api.localMix).toHaveBeenCalledTimes(4);
    // No polling.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(api.localMix).toHaveBeenCalledTimes(4);
  });

  it("keeps one read in flight, and asks once more for what arrived meanwhile", async () => {
    await waitingPage();
    let finish = () => {};
    api.localMix.mockImplementation(() => new Promise((resolve) => (finish = () => resolve(empty()))));
    await vi.advanceTimersByTimeAsync(5000);
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    expect(api.localMix).toHaveBeenCalledTimes(3);
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(api.localMix).toHaveBeenCalledTimes(3);
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(api.localMix).toHaveBeenCalledTimes(4);
  });

  it("fills once the mix has rows, then stops: a filled page is never reordered", async () => {
    await waitingPage();
    api.localMix.mockResolvedValue(filled(track(9), track(1)));
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(5000);
    expect(screen.getByText("Song 9")).toBeTruthy();
    expect(screen.getByText("2 tracks")).toBeTruthy();
    expect(screen.queryByText(WAITING)).toBeNull();
    expect((document.querySelector(".btn-play") as HTMLButtonElement).disabled).toBe(false);
    expect(listeners()).toEqual([0, 0]);

    api.localMix.mockResolvedValue(filled(track(1), track(9)));
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    emit(LOCAL_MIXES_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(api.localMix).toHaveBeenCalledTimes(3);
    const rows = [...document.querySelectorAll("tr[data-row-index] .title-text")].map((el) => el.textContent?.trim());
    expect(rows).toEqual(["Song 9", "Song 1"]);

    // The filled rows are what Play takes.
    vi.useRealTimers();
    await fireEvent.click(document.querySelector(".btn-play") as HTMLElement);
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    expect(api.playTracks.mock.calls[0][0][0].track_id).toBe("local:t9");
  });

  it("keeps the empty state when a re-read fails, and tries again with the next event", async () => {
    await waitingPage();
    api.localMix.mockRejectedValueOnce("the library is still opening").mockResolvedValue(filled(track(9)));
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(5000);
    expect(screen.getByText(WAITING)).toBeTruthy();
    expect(screen.queryByText(t("local.error.opening"))).toBeNull();
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(5000);
    expect(screen.getByText("Song 9")).toBeTruthy();
  });

  it("becomes the gone state when the seed leaves the library, and stops", async () => {
    await waitingPage();
    api.localMix.mockRejectedValue("that mix is not in the library any more");
    emit(LOCAL_MIXES_CHANGED_EVENT);
    await vi.advanceTimersByTimeAsync(5000);
    expect(screen.getByText(t("local.mix.gone"))).toBeTruthy();
    expect(listeners()).toEqual([0, 0]);
  });

  it("unsubscribes when the page goes, dropping what was waiting", async () => {
    await waitingPage();
    emit(LOCAL_ANALYSIS_CHANGED_EVENT);
    cleanup();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(listeners()).toEqual([0, 0]);
    expect(api.localMix).toHaveBeenCalledTimes(2);
  });

  it.each([
    ["a similar mix with tracks", "similar:t9", filled(track(9))],
    ["a mix of another kind", "genre:jazz", page([track(1)], 1)],
  ] as const)("does not listen for %s", async (_, id, answer) => {
    api.localMix.mockResolvedValue(answer);
    mount({ id });
    await waitFor(() => expect(document.querySelector("tr[data-row-index]")).toBeTruthy());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(listeners()).toEqual([0, 0]);
    expect(api.localMix).toHaveBeenCalledTimes(1);
  });
});

describe("the flow order control", () => {
  const flowRows = [track(3), track(1), track(2)];
  const answer = async (_id: string, _page: unknown, order?: string) =>
    page(order === "flow" ? flowRows : [track(1), track(2), track(3)], 3);
  const titles = () => [...document.querySelectorAll("tr[data-row-index] .title-text")].map((el) => el.textContent?.trim());

  it("reloads the mix in flow order, plays and saves it so, and remembers the choice for that mix", async () => {
    api.localMix.mockImplementation(answer);
    const { playlistActions } = mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(api.localMix.mock.calls[0]).toEqual(["genre:jazz", { offset: 0, limit: 200 }]);
    const group = screen.getByRole("radiogroup", { name: "Track order" });
    expect(within(group).getByRole("radio", { name: "Mix order" }).getAttribute("aria-checked")).toBe("true");

    await fireEvent.click(within(group).getByRole("radio", { name: "Flow order" }));
    await waitFor(() => expect(titles()).toEqual(["Song 3", "Song 1", "Song 2"]));
    expect(api.localMix.mock.calls[1]).toEqual(["genre:jazz", { offset: 0, limit: 200 }, "flow"]);
    expect(within(group).getByRole("radio", { name: "Flow order" }).getAttribute("aria-checked")).toBe("true");

    await fireEvent.click(document.querySelector(".btn-play") as HTMLElement);
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    expect(api.playTracks.mock.calls[0][0].map((item: { track_id: string }) => item.track_id)).toEqual([
      "local:t3",
      "local:t1",
      "local:t2",
    ]);
    await fireEvent.click(screen.getByRole("button", { name: t("local.mix.saveAsPlaylist") }));
    const actions = playlistActions as unknown as { openCreateOxitide: ReturnType<typeof vi.fn> };
    await waitFor(() => expect(actions.openCreateOxitide).toHaveBeenCalled());
    expect(actions.openCreateOxitide.mock.calls[0][0].map((row: { track: string }) => row.track)).toEqual([
      "local:t3",
      "local:t1",
      "local:t2",
    ]);

    // Another visit of the same mix starts in flow order; another mix does not.
    cleanup();
    api.localMix.mockClear();
    mount();
    await waitFor(() => expect(titles()).toEqual(["Song 3", "Song 1", "Song 2"]));
    expect(api.localMix.mock.calls[0][2]).toBe("flow");
    cleanup();
    api.localMix.mockClear();
    mount({ id: "decade:1990" });
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(api.localMix.mock.calls[0]).toHaveLength(2);
  });

  it("waits for the other order before it plays, and keeps the rows meanwhile", async () => {
    let finish = () => {};
    api.localMix.mockImplementation((id: string, p: unknown, order?: string) =>
      order === "flow"
        ? new Promise((resolve) => (finish = () => resolve(page(flowRows, 3))))
        : answer(id, p, order),
    );
    mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("radio", { name: "Flow order" }));
    expect(titles()).toEqual(["Song 1", "Song 2", "Song 3"]);
    await fireEvent.click(document.querySelector(".btn-play") as HTMLElement);
    expect(api.playTracks).not.toHaveBeenCalled();
    finish();
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    expect(api.playTracks.mock.calls[0][0][0].track_id).toBe("local:t3");
  });

  it("plays at once when the user goes back before the other order has loaded, and drops its answer", async () => {
    let finish = () => {};
    api.localMix.mockImplementation((id: string, p: unknown, order?: string) =>
      order === "flow"
        ? new Promise((resolve) => (finish = () => resolve(page(flowRows, 3))))
        : answer(id, p, order),
    );
    mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("radio", { name: "Flow order" }));
    await fireEvent.click(screen.getByRole("radio", { name: "Mix order" }));
    await fireEvent.click(document.querySelector(".btn-play") as HTMLElement);
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    expect(api.playTracks.mock.calls[0][0][0].track_id).toBe("local:t1");
    finish();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(titles()).toEqual(["Song 1", "Song 2", "Song 3"]);
    expect(screen.getByRole("radio", { name: "Mix order" }).getAttribute("aria-checked")).toBe("true");
  });

  it("goes back to the order it shows when the other cannot be read", async () => {
    api.localMix.mockImplementation((id: string, p: unknown, order?: string) =>
      order === "flow" ? Promise.reject("the library is still opening") : answer(id, p, order),
    );
    mount();
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("radio", { name: "Flow order" }));
    await waitFor(() =>
      expect(screen.getByRole("radio", { name: "Mix order" }).getAttribute("aria-checked")).toBe("true"),
    );
    expect(titles()).toEqual(["Song 1", "Song 2", "Song 3"]);
    expect((toasts as unknown as { show: ReturnType<typeof vi.fn> }).show).toHaveBeenCalledWith(
      t("local.error.opening"),
      { severity: "error" },
    );
  });

  it.each([
    ["similar", "similar:t9"],
    ["flow", "flow:calm"],
  ] as const)("is not offered for a %s mix, which is in flow order already", async (kind, id) => {
    api.localMix.mockResolvedValue(page([track(1)], 1, { id, kind, parts: { band: "calm" } }));
    mount({ id });
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    expect(screen.queryByRole("radiogroup", { name: "Track order" })).toBeNull();
  });
});
