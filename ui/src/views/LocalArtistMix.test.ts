// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { LocalMixShelf } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav } from "../lib/nav.svelte";
import { fakePlayer } from "../lib/test/fakes";
import LocalArtist from "./LocalArtist.svelte";

const api = vi.hoisted(() => ({
  libraryArtist: vi.fn(),
  libraryTracks: vi.fn(),
  localArtistMix: vi.fn(),
  // The hero's tint: no palette in tests.
  analyzeCover: vi.fn(async () => Promise.reject(new Error("no palette"))),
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

beforeEach(() => {
  vi.clearAllMocks();
  api.libraryArtist.mockResolvedValue({ artist: { artist: "local:band1", name: "Band" }, albums: [] });
  api.libraryTracks.mockResolvedValue({
    items: [{ track: "local:t1", title: "Song 1", artist: "Band", duration_secs: 60, available: true }],
    total: 1,
  });
});
afterEach(cleanup);

function mix(trackCount: number): { mix: LocalMixShelf; items: { items: never[]; total: number } } {
  return {
    mix: {
      id: "artist:band1",
      kind: "artist",
      parts: { artist: { ref: "local:band1", name: trackCount > 0 ? "Band" : "" } },
      track_count: trackCount,
      covers: [], artists: [],
    },
    items: { items: [], total: trackCount },
  };
}

function mount() {
  const nav = { goto: vi.fn(), route: { name: "artist", id: "local:band1" } } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
  const favorites = {
    hydrated: true,
    trackRevision: 0,
    hasTrack: vi.fn(() => false),
    hasAlbum: vi.fn(() => false),
    hasArtist: vi.fn(() => false),
    toggleArtist: vi.fn(async () => true),
    pendingRemovalsToDrop: vi.fn(() => []),
  } as unknown as Favorites;
  render(LocalArtist, {
    id: "local:band1",
    nav,
    player: fakePlayer(),
    favorites,
    toasts: { show: vi.fn(), toasts: [] } as never,
  });
  return Object.assign(nav, { favorites });
}

describe("The Local artist's head", () => {
  it("is TIDAL's artist hero: the name, the album count, and a heart for the Local artist", async () => {
    api.localArtistMix.mockResolvedValue(mix(0));
    api.libraryArtist.mockResolvedValue({
      artist: { artist: "local:band1", name: "Band" },
      albums: [{ album: "local:b1", title: "Album 1", artist: "Band", compilation: false }],
    });
    const { favorites } = mount();
    expect(await screen.findByRole("heading", { name: "Band" })).toBeTruthy();
    expect(screen.getByText(t("albums.count", { count: 1 }))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("artist.favorite") }));
    expect(favorites.toggleArtist).toHaveBeenCalledWith("local:band1");
  });

  it("counts the tracks of an artist with no album of its own", async () => {
    api.localArtistMix.mockResolvedValue(mix(0));
    mount();
    expect(await screen.findByText(t("common.trackCount", { count: 1 }))).toBeTruthy();
    expect(screen.queryByText(t("albums.count", { count: 0 }))).toBeNull();
  });

  it("draws the artist's four covers two by two in the portrait when it has no picture (T6)", async () => {
    api.localArtistMix.mockResolvedValue(mix(0));
    const covers = ["local:a", "local:b", "local:c", "local:d"];
    api.libraryArtist.mockResolvedValue({ artist: { artist: "local:band1", name: "Band", art: "local:a", covers }, albums: [] });
    mount();
    const portrait = await screen.findByRole("img", { name: "Band" });
    expect(portrait.classList.contains("collage")).toBe(true);
    expect(portrait.querySelectorAll(".cover")).toHaveLength(4);
  });
});

describe("Artist mix", () => {
  it("opens the artist's mix by the id the backend gave when the mix has tracks", async () => {
    api.localArtistMix.mockResolvedValue(mix(5));
    const nav = mount();
    const button = await screen.findByRole("button", { name: t("artist.mix") });
    expect(api.localArtistMix).toHaveBeenCalledWith("local:band1", { offset: 0, limit: 1 });
    await fireEvent.click(button);
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-mix", id: "artist:band1" });
  });

  it("is not offered when the artist has no mix", async () => {
    api.localArtistMix.mockResolvedValue(mix(0));
    mount();
    await screen.findByText("Song 1");
    await waitFor(() => expect(api.localArtistMix).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: t("artist.mix") })).toBeNull();
  });

  it("leaves the page as it was when the mix cannot be read", async () => {
    api.localArtistMix.mockRejectedValue("the library is still opening");
    mount();
    await screen.findByText("Song 1");
    await waitFor(() => expect(api.localArtistMix).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: t("artist.mix") })).toBeNull();
    expect(screen.getByRole("heading", { name: "Band" })).toBeTruthy();
    expect(screen.queryByText(t("local.error.opening"))).toBeNull();
  });
});
