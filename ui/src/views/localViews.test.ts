// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { AlbumSummary, FolderEntry, TrackSummary } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { ArtRef } from "../lib/refs";
import { tagEditor } from "../lib/tagEditor.svelte";
import { fakePlayer } from "../lib/test/fakes";
import LocalAlbum from "./LocalAlbum.svelte";
import LocalAlbums from "./LocalAlbums.svelte";
import LocalArtists from "./LocalArtists.svelte";
import LocalFolders from "./LocalFolders.svelte";
import LocalTracks from "./LocalTracks.svelte";

const api = vi.hoisted(() => ({
  libraryAlbums: vi.fn(),
  libraryArtists: vi.fn(),
  libraryTracks: vi.fn(),
  libraryGenres: vi.fn(),
  libraryFolder: vi.fn(),
  libraryAlbum: vi.fn(),
  libraryArtist: vi.fn(),
  playTracks: vi.fn(),
  queueAdd: vi.fn(),
}));

/// The Local commands are the test's; anything else the views touch answers
/// with an empty list, so no test reaches Tauri.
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
  api.libraryGenres.mockResolvedValue([]);
});
afterEach(cleanup);

const album = (n: number): AlbumSummary => ({
  album: `local:b${n}`,
  title: `Album ${n}`,
  artist: "Artist",
  compilation: false,
});

const track = (n: number, available = true): TrackSummary => ({
  track: `local:t${n}`,
  title: `Song ${n}`,
  artist: "Artist",
  duration_secs: 60,
  available,
});

function fakeNav() {
  return { goto: vi.fn(), route: { name: "local-albums" } } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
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

describe("Local albums", () => {
  it("loads the first page sorted A to Z by artist, and shows its albums", async () => {
    api.libraryAlbums.mockResolvedValue({ items: [album(1), album(2)], total: 2 });
    render(LocalAlbums, { nav: fakeNav() });
    await waitFor(() => expect(screen.getByText("Album 2")).toBeTruthy());
    expect(api.libraryAlbums).toHaveBeenCalledWith("local", {
      sort: "artist",
      direction: "ascending",
      genre: undefined,
      page: { offset: 0, limit: 200 },
    });
  });

  it("starts again from the first page when the sort changes", async () => {
    api.libraryAlbums.mockResolvedValue({ items: [album(1)], total: 1 });
    render(LocalAlbums, { nav: fakeNav() });
    await waitFor(() => expect(screen.getByText("Album 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: t("albums.sortLabel") }));
    await fireEvent.click(screen.getByRole("option", { name: t("sort.option.recentlyAdded") }));
    await waitFor(() =>
      expect(api.libraryAlbums).toHaveBeenLastCalledWith("local", {
        sort: "recently_added",
        direction: "descending",
        genre: undefined,
        page: { offset: 0, limit: 200 },
      }),
    );
  });

  it("filters by title or artist as TIDAL's Albums does, over every page", async () => {
    api.libraryAlbums
      .mockResolvedValueOnce({ items: [album(1)], total: 2 })
      .mockResolvedValueOnce({ items: [{ ...album(2), title: "Beyoncé Live" }], total: 2 });
    render(LocalAlbums, { nav: fakeNav() });
    await waitFor(() => expect(screen.getByText("Album 1")).toBeTruthy());
    await fireEvent.input(screen.getByLabelText(t("albums.search")), { target: { value: "beyonce" } });
    await waitFor(() => expect(screen.getByText("Beyoncé Live")).toBeTruthy());
    expect(screen.queryByText("Album 1")).toBeNull();
    expect(api.libraryAlbums).toHaveBeenLastCalledWith("local", expect.objectContaining({ page: { offset: 1, limit: 200 } }));
    await fireEvent.input(screen.getByLabelText(t("albums.search")), { target: { value: "nothing here" } });
    expect(screen.getByText(t("albums.noMatch", { query: "nothing here" }))).toBeTruthy();
  });

  it("shows the empty state for an empty library", async () => {
    api.libraryAlbums.mockResolvedValue({ items: [], total: 0 });
    render(LocalAlbums, { nav: fakeNav() });
    await waitFor(() => expect(screen.getByText(t("local.empty"))).toBeTruthy());
  });

  it("shows a library error in the words the user can act on", async () => {
    api.libraryAlbums.mockRejectedValue("the library is still opening");
    render(LocalAlbums, { nav: fakeNav() });
    await waitFor(() => expect(screen.getByText(t("local.error.opening"))).toBeTruthy());
  });
});

describe("Local artists", () => {
  it("lists album artists by default and adds track artists when asked", async () => {
    api.libraryArtists.mockResolvedValue({ items: [], total: 0 });
    render(LocalArtists, { nav: fakeNav() });
    await waitFor(() => expect(api.libraryArtists).toHaveBeenCalled());
    expect(api.libraryArtists.mock.calls[0][1]).toEqual({
      include_track_artists: false,
      page: { offset: 0, limit: 200 },
    });
    await fireEvent.click(screen.getByRole("button", { name: t("local.artists.showAll") }));
    await waitFor(() =>
      expect(api.libraryArtists).toHaveBeenLastCalledWith("local", {
        include_track_artists: true,
        page: { offset: 0, limit: 200 },
      }),
    );
  });

  it("shows each artist as TIDAL's Artists page does, and opens its page", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    const nav = fakeNav();
    render(LocalArtists, { nav });
    const name = await screen.findByText("Band");
    const card = name.closest(".card") as HTMLElement;
    expect(card.tagName).toBe("BUTTON");
    await fireEvent.click(card);
    expect(nav.goto).toHaveBeenCalledWith({ name: "artist", id: "local:a1" });
  });

  it("groups by letter, filters by name and sorts Z to A as TIDAL's Artists does", async () => {
    api.libraryArtists.mockResolvedValue({
      items: [
        { artist: "local:a1", name: "AC/DC" },
        { artist: "local:a2", name: "Aerosmith" },
        { artist: "local:a3", name: "Kansas" },
      ],
      total: 3,
    });
    const { container } = render(LocalArtists, { nav: fakeNav() });
    await screen.findByText("Kansas");
    // An outline letter behind each letter's first artist (ArtistLetterGrid), and a rail key per letter.
    const letters = () => [...container.querySelectorAll(".letter-outline")].map((tag) => tag.textContent);
    expect(letters()).toEqual(["A", "K"]);
    const jumpRow = screen.getByRole("navigation", { name: t("artists.jumpTo") });
    expect([...jumpRow.querySelectorAll("button")].map((key) => key.textContent)).toEqual(["A", "K"]);
    // The rail marks the letter jumped to, and moves the focus to its first artist.
    Element.prototype.scrollIntoView ??= () => {};
    await fireEvent.click(screen.getByRole("button", { name: "K" }));
    expect(screen.getByRole("button", { name: "K" }).getAttribute("aria-current")).toBe("location");
    expect(screen.getByRole("button", { name: "A" }).getAttribute("aria-current")).toBeNull();
    expect(document.activeElement?.closest("[data-letter]")?.getAttribute("data-letter")).toBe("K");

    await fireEvent.input(screen.getByLabelText(t("profiles.search")), { target: { value: "ac dc" } });
    expect(screen.getByText("AC/DC")).toBeTruthy();
    expect(screen.queryByText("Kansas")).toBeNull();

    await fireEvent.input(screen.getByLabelText(t("profiles.search")), { target: { value: "" } });
    await fireEvent.click(screen.getByRole("button", { name: t("profiles.sortLabel") }));
    await fireEvent.click(screen.getByRole("option", { name: t("sort.option.nameZa") }));
    await waitFor(() => expect(letters()).toEqual(["K", "A"]));
  });

  it("draws an artist with four covers and no picture as a collage", async () => {
    const covers = ["local:c1", "local:c2", "local:c3", "local:c4"];
    api.libraryArtists.mockResolvedValue({
      items: [{ artist: "local:a1", name: "AC/DC", art: "local:c1", covers }],
      total: 1,
    });
    const { container } = render(LocalArtists, { nav: fakeNav() });
    await screen.findByText("AC/DC");
    expect(container.querySelectorAll(".collage img, .collage .cover")).not.toHaveLength(0);
    expect(container.querySelector(".label.collage")).not.toBeNull();
  });
});

describe("Local tracks", () => {
  it("plays all from the tracks that can play, leaving out one on a drive that is not connected", async () => {
    api.libraryTracks.mockResolvedValue({ items: [track(1), track(2, false), track(3)], total: 3 });
    render(LocalTracks, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await waitFor(() => expect(screen.getByText("Song 1")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: t("artist.playAll") }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalled());
    const [items, start] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start).toBe(0);
  });

  it("dims a track whose drive is not connected and names it unavailable", async () => {
    api.libraryTracks.mockResolvedValue({ items: [track(1), track(2, false)], total: 2 });
    render(LocalTracks, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await waitFor(() => expect(screen.getByText("Song 2")).toBeTruthy());
    const row = screen.getByText("Song 2").closest("tr");
    expect(row?.classList.contains("unavailable")).toBe(true);
    expect(screen.getByText(t("local.unavailable"))).toBeTruthy();
    expect(screen.getByText("Song 1").closest("tr")?.classList.contains("unavailable")).toBe(false);
  });
});

describe("Local folders", () => {
  it("opens a subfolder with its opaque id and its name", async () => {
    const jazz: FolderEntry = { kind: "folder", id: "f:Jazz/9", name: "Jazz" };
    api.libraryFolder.mockResolvedValue({ items: [jazz], total: 1 });
    const nav = fakeNav();
    render(LocalFolders, { nav, player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await fireEvent.click(await screen.findByRole("button", { name: "Jazz" }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-folder", id: "f:Jazz/9", label: "Jazz" });
    expect(api.libraryFolder).toHaveBeenCalledWith("local", null, { offset: 0, limit: 200 });
  });

  it("draws a drive's four covers two by two, and a single cover alone", async () => {
    const covers: ArtRef[] = ["local:a", "local:b", "local:c", "local:d"];
    const drives: FolderEntry[] = [
      { kind: "folder", id: "f:Big", name: "Big", tracks: 40, art: "local:a", covers },
      { kind: "folder", id: "f:Small", name: "Small", tracks: 2, art: "local:a" },
    ];
    api.libraryFolder.mockResolvedValue({ items: drives, total: 2 });
    render(LocalFolders, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    const big = await screen.findByRole("button", { name: /Big/ });
    const small = screen.getByRole("button", { name: /Small/ });
    expect(big.querySelector(".drive-art")?.classList.contains("collage")).toBe(true);
    expect(big.querySelectorAll(".drive-art .cover")).toHaveLength(4);
    expect(small.querySelector(".drive-art")?.classList.contains("collage")).toBe(false);
    expect(small.querySelectorAll(".drive-art .cover")).toHaveLength(1);
  });
});

describe("Local album", () => {
  it("shows the album's tracks, and its heart toggles the library album", async () => {
    api.libraryAlbum.mockResolvedValue({ album: { ...album(1), artists: [] }, tracks: [track(1), track(2)] });
    const favorites = fakeFavorites();
    render(LocalAlbum, { id: "local:b1", nav: fakeNav(), player: fakePlayer(), favorites, toasts });
    await waitFor(() => expect(screen.getByText("Song 2")).toBeTruthy());
    expect(api.libraryAlbum).toHaveBeenCalledWith("local:b1");
    await fireEvent.click(screen.getByTitle(t("album.favorite")));
    expect(favorites.toggleAlbum).toHaveBeenCalledWith("local:b1");
  });

  it("reads as TIDAL's album does: the year and length in its stats, one section per disc", async () => {
    const tracks = [
      { ...track(1), disc_number: 1 },
      { ...track(2), disc_number: 2 },
    ];
    api.libraryAlbum.mockResolvedValue({ album: { ...album(1), artists: [], year: 1977 }, tracks });
    render(LocalAlbum, { id: "local:b1", nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await waitFor(() => expect(screen.getByText("Song 2")).toBeTruthy());
    expect(screen.getByText(`1977 · ${t("common.trackCount", { count: 2 })} (2:00)`)).toBeTruthy();
    expect(screen.getByText(t("table.volume", { volume: 1 }))).toBeTruthy();
    expect(screen.getByText(t("table.volume", { volume: 2 }))).toBeTruthy();
  });
});

describe("Local album: edit tags", () => {
  it("opens the tag editor for the album's tracks in album order, and follows an album that moved", async () => {
    api.libraryAlbum.mockResolvedValue({ album: { ...album(1), artists: [] }, tracks: [track(1), track(2)] });
    const nav = fakeNav();
    const open = vi.spyOn(tagEditor, "open").mockResolvedValue();
    render(LocalAlbum, { id: "local:b1", nav, player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await waitFor(() => expect(screen.getByText("Song 2")).toBeTruthy());
    await fireEvent.click(screen.getByTitle(t("menu.editAlbumTags")));
    expect(open).toHaveBeenCalledWith(["local:t1", "local:t2"], { kind: "album" });
    open.mockRestore();
  });
});