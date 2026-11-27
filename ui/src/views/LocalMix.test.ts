// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { LocalMixPage, LocalMixShelf, TrackSummary } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { PlaylistActions } from "../lib/playlists.svelte";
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

beforeEach(() => vi.clearAllMocks());
afterEach(cleanup);

const track = (n: number, available = true): TrackSummary => ({
  track: `local:t${n}`,
  title: `Song ${n}`,
  artist: "Artist",
  duration_secs: 60,
  available,
});

function header(patch: Partial<LocalMixShelf> = {}): LocalMixShelf {
  return { id: "genre:jazz", kind: "genre", parts: { genre: "Jazz" }, track_count: 3, covers: [], ...patch };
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
});
