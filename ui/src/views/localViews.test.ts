// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { AlbumSummary, FolderEntry, TrackSummary } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Favorites } from "../lib/favorites.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { ArtRef } from "../lib/refs";
import { clearSpotlights } from "../lib/artistSpotlight";
import { sortMemory } from "../lib/sortMemory.svelte";
import { tagEditor } from "../lib/tagEditor.svelte";
import { fakePlayer } from "../lib/test/fakes";
import { installMemoryStorage } from "../lib/test/memoryStorage";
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
  getArtistTopPlays: vi.fn(),
  getTrackSummaries: vi.fn(),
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
  Element.prototype.scrollIntoView ??= () => {};
  installMemoryStorage();
});

beforeEach(() => {
  vi.clearAllMocks();
  api.libraryGenres.mockResolvedValue([]);
  api.libraryArtist.mockResolvedValue({ artist: { artist: "local:a1", name: "Band" }, albums: [] });
  api.getArtistTopPlays.mockResolvedValue([]);
  api.getTrackSummaries.mockResolvedValue([]);
  // The artist pages remember their sort for the session, and the panel its answers:
  // each test starts in name order with nothing loaded.
  sortMemory()?.setChoice("artists:local", "name");
  clearSpotlights();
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
      genres: undefined,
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
        genres: undefined,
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
  const sections = (container: HTMLElement) =>
    [...container.querySelectorAll("section.sec")].map((section) => section.getAttribute("data-section"));

  it("lists everyone by name, the artists only on tracks included", async () => {
    api.libraryArtists.mockResolvedValue({ items: [], total: 0 });
    render(LocalArtists, { nav: fakeNav(), toasts });
    await waitFor(() => expect(api.libraryArtists).toHaveBeenCalled());
    expect(api.libraryArtists.mock.calls[0][1]).toEqual({
      include_track_artists: true,
      sort: "name",
      genres: undefined,
      page: { offset: 0, limit: 200 },
    });
  });

  it("lists the artists as an index in name order, and opens an artist's page", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    const nav = fakeNav();
    const { container } = render(LocalArtists, { nav, toasts });
    await screen.findAllByText("Band");
    expect(container.querySelector(".card")).toBeNull();
    const row = container.querySelector<HTMLButtonElement>("button.row")!;
    expect(row.textContent).toContain("Band");
    await fireEvent.click(row);
    expect(nav.goto).toHaveBeenCalledWith({ name: "artist", id: "local:a1" });
  });

  it("files by section with The under the next word, jumps from a letter, filters and sorts Z to A", async () => {
    api.libraryArtists.mockResolvedValue({
      items: [
        { artist: "local:a1", name: "AC/DC" },
        { artist: "local:a2", name: "Aerosmith" },
        { artist: "local:a3", name: "Kansas" },
        { artist: "local:a4", name: "The Animals" },
      ],
      total: 4,
    });
    const { container } = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findAllByText("Kansas");
    expect(sections(container)).toEqual(["A", "K"]);
    const names = [...container.querySelectorAll("button.row .nm")].map((name) => name.textContent);
    expect(names).toEqual(["AC/DC", "Aerosmith", "The Animals", "Kansas"]);
    expect(container.querySelector("button.row .the")?.textContent).toBe("The");

    // A section's letter opens the jump: every key, the empty ones disabled, each with its count.
    await fireEvent.click(screen.getByRole("button", { name: `K, ${t("artists.jumpTo")}` }));
    const picker = await screen.findByRole("dialog", { name: t("artists.jumpTo") });
    const keys = [...picker.querySelectorAll<HTMLButtonElement>("button")];
    expect(keys).toHaveLength(28);
    expect(keys[0].getAttribute("aria-label")).toBe(t("artists.jumpKey", { section: t("artists.section.numbers"), count: 0 }));
    expect(keys[0].disabled).toBe(true);
    const k = screen.getByRole("button", { name: t("artists.jumpKey", { section: "K", count: 1 }) });
    expect(k.classList.contains("on")).toBe(true);
    expect(document.activeElement).toBe(k);
    await fireEvent.click(k);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(document.activeElement?.textContent).toContain("Kansas"));

    // Typing a letter in the list jumps there too.
    await fireEvent.keyDown(document.activeElement!, { key: "a" });
    await waitFor(() => expect(document.activeElement?.textContent).toContain("AC/DC"));

    await fireEvent.input(screen.getByLabelText(t("profiles.search")), { target: { value: "ac dc" } });
    expect(screen.getAllByText("AC/DC").length).toBeGreaterThan(0);
    expect(container.textContent).not.toContain("Kansas");

    await fireEvent.input(screen.getByLabelText(t("profiles.search")), { target: { value: "" } });
    await fireEvent.click(screen.getByRole("button", { name: t("profiles.sortLabel") }));
    await fireEvent.click(screen.getByRole("option", { name: t("sort.option.nameZa") }));
    await waitFor(() => expect(sections(container)).toEqual(["K", "A"]));
  });

  it("asks the library for Date added, draws the records, and remembers the order", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    const first = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findAllByText("Band");
    await fireEvent.click(screen.getByRole("button", { name: t("profiles.sortLabel") }));
    await fireEvent.click(screen.getByRole("option", { name: t("table.column.added") }));
    await waitFor(() =>
      expect(api.libraryArtists).toHaveBeenLastCalledWith("local", {
        include_track_artists: true,
        sort: "recently_added",
        genres: undefined,
        page: { offset: 0, limit: 200 },
      }),
    );
    await waitFor(() => expect(first.container.querySelector(".card")).not.toBeNull());
    expect(first.container.querySelector(".artist-index")).toBeNull();

    first.unmount();
    api.libraryArtists.mockClear();
    render(LocalArtists, { nav: fakeNav(), toasts });
    await waitFor(() => expect(api.libraryArtists).toHaveBeenCalled());
    expect(api.libraryArtists.mock.calls[0][1]).toEqual(expect.objectContaining({ sort: "recently_added" }));
  });

  it("draws an artist with four covers and no picture as a collage", async () => {
    const covers = ["local:c1", "local:c2", "local:c3", "local:c4"];
    api.libraryArtists.mockResolvedValue({
      items: [{ artist: "local:a1", name: "AC/DC", art: "local:c1", covers }],
      total: 1,
    });
    const { container } = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findAllByText("AC/DC");
    expect(container.querySelectorAll(".collage img, .collage .cover")).not.toHaveLength(0);
    expect(container.querySelector(".portrait .collage")).not.toBeNull();
  });

  it("shows an artist with no picture by its initial, not a music note", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "The Runaways" }], total: 1 });
    const { container } = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findAllByText("Runaways", { exact: false });
    expect(container.querySelector("button.row .portrait .initial")?.textContent).toBe("R");
  });

  it("lists the artist's tracks until three have been played, oldest album first", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    api.libraryArtist.mockResolvedValue({
      artist: { artist: "local:a1", name: "Band" },
      albums: [album(1), { ...album(2), year: 1999 }, { ...album(3), year: 1971 }],
    });
    api.libraryTracks.mockResolvedValue({ items: [track(1), track(2)], total: 2 });
    api.getArtistTopPlays.mockResolvedValue([
      { track_id: "local:t2", title: "Song 2", artist: "Band", album: "Album 1", plays: 5, listened_ms: 1 },
    ]);
    api.getTrackSummaries.mockResolvedValue([track(2)]);
    const { container } = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findByText("Song 1");
    expect(screen.queryByText(t("artists.mostPlayed"))).toBeNull();
    expect(screen.getByRole("heading", { name: t("route.tracks") })).toBeTruthy();
    expect(api.libraryTracks.mock.calls[0][1]).toEqual(expect.objectContaining({ sort: "year", direction: "ascending" }));
    // The album with no year comes last.
    expect([...container.querySelectorAll(".albums b")].map((title) => title.textContent)).toEqual([
      "Album 3",
      "Album 2",
      "Album 1",
    ]);
    expect(screen.queryByRole("button", { name: t("artist.viewAll") })).toBeNull();
  });

  it("shows eight albums and a way to the rest, and only tracks for a guest", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    api.libraryArtist.mockResolvedValue({
      artist: { artist: "local:a1", name: "Band" },
      albums: Array.from({ length: 10 }, (_, i) => album(i + 1)),
    });
    api.libraryTracks.mockResolvedValue({ items: [track(1)], total: 1 });
    const nav = fakeNav();
    const first = render(LocalArtists, { nav, toasts });
    await screen.findByText("Song 1");
    expect(first.container.querySelectorAll(".albums li")).toHaveLength(8);
    await fireEvent.click(screen.getByRole("button", { name: t("artist.viewAll") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "artist", id: "local:a1" });

    first.unmount();
    clearSpotlights();
    api.libraryArtist.mockResolvedValue({ artist: { artist: "local:a1", name: "Band" }, albums: [] });
    const guest = render(LocalArtists, { nav, toasts });
    await screen.findByText("Song 1");
    expect(guest.container.querySelector(".facts")?.textContent?.trim()).toBe(t("common.trackCount", { count: 1 }));
  });

  it("shows the artist in the panel: albums uncropped, most played, and plays the artist", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    api.libraryArtist.mockResolvedValue({
      artist: { artist: "local:a1", name: "Band" },
      albums: [{ ...album(1), year: 1999, track_count: 8 }],
    });
    api.libraryTracks.mockResolvedValue({ items: [track(1), track(2), track(3)], total: 3 });
    const plays = (n: number, count: number) => ({
      track_id: `local:t${n}`,
      title: `Song ${n}`,
      artist: "Band",
      album: "Album 1",
      plays: count,
      listened_ms: 1,
    });
    api.getArtistTopPlays.mockResolvedValue([plays(2, 5), plays(3, 4), plays(1, 2)]);
    api.getTrackSummaries.mockResolvedValue([track(2), track(3), track(1)]);
    render(LocalArtists, { nav: fakeNav(), toasts });

    expect(await screen.findByText("Album 1")).toBeTruthy();
    expect(screen.getByText(t("artists.albumLine", { year: "1999", count: 8 }))).toBeTruthy();
    expect(screen.getByText(t("artists.facts", { albums: 1, tracks: 3 }))).toBeTruthy();
    expect(screen.getByText(t("artists.mostPlayed"))).toBeTruthy();
    expect(screen.getByText(t("stats.plays", { count: 5 }))).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: t("menu.play") }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalled());
    const [items, start] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "local:t2", "local:t3"]);
    expect(start).toBe(0);

    // A most played track plays the artist from that track.
    await fireEvent.click(screen.getByTitle("Song 2"));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(2));
    expect(api.playTracks.mock.calls[1][1]).toBe(1);
  });
});

describe("Local tracks", () => {
  it("opens with a small page, and a filter loads the rest in one large one", async () => {
    const all = Array.from({ length: 450 }, (_, i) => track(i + 1));
    api.libraryTracks.mockImplementation(async (_source: string, query: { page: { offset: number; limit: number } }) => ({
      items: all.slice(query.page.offset, query.page.offset + query.page.limit),
      total: all.length,
    }));
    render(LocalTracks, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await screen.findByText("Song 1");
    await fireEvent.input(screen.getByLabelText(t("filter.tracks")), { target: { value: "song 450" } });
    await screen.findByText("Song 450");
    expect(api.libraryTracks.mock.calls.map(([, query]) => query.page)).toEqual([
      { offset: 0, limit: 200 },
      { offset: 200, limit: 2000 },
    ]);
  });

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

describe("Local tracks' header", () => {
  it("has Sort beside the field, and gives a sort's chips a line of their own under it", async () => {
    api.libraryTracks.mockResolvedValue({ items: [track(1), track(2)], total: 2 });
    const { container } = render(LocalTracks, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await screen.findByText("Song 1");
    const head = container.querySelector<HTMLElement>("header.page-head")!;
    expect(head.contains(screen.getByRole("combobox", { name: t("filter.tracks") }))).toBe(true);
    expect(head.querySelector(".sort-bar")).not.toBeNull();
    expect(container.querySelector(".table-tools")).toBeNull();

    await fireEvent.click(screen.getByTitle(t("table.sortBy", { column: t("table.column.title") })));
    await waitFor(() => expect(container.querySelector(".table-tools .sort-bar .chip")).not.toBeNull());
    expect(head.querySelector(".sort-bar")).toBeNull();
    expect(head.compareDocumentPosition(container.querySelector(".table-tools")!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Without a sort they go back up.
    await fireEvent.click(container.querySelector<HTMLElement>(".table-tools .chip-remove")!);
    await waitFor(() => expect(head.querySelector(".sort-bar")).not.toBeNull());
    expect(container.querySelector(".table-tools")).toBeNull();
  });
});

describe("Local's filters forgive a typing mistake", () => {
  const said = () => screen.getByText(/Showing results for/).textContent;

  it("in Tracks, over the table", async () => {
    api.libraryTracks.mockResolvedValue({
      items: [{ ...track(1), title: "Enter Sandman" }, { ...track(2), title: "Paranoid" }],
      total: 2,
    });
    render(LocalTracks, { nav: fakeNav(), player: fakePlayer(), favorites: fakeFavorites(), toasts });
    await screen.findByText("Paranoid");
    const field = screen.getByRole("combobox");
    await fireEvent.input(field, { target: { value: "paranoyd" } });
    expect(said()).toBe("Showing results for Paranoid");
    expect(screen.queryByText("Enter Sandman")).toBeNull();
    await fireEvent.input(field, { target: { value: "enter" } });
    expect(screen.queryByText(/Showing results for/)).toBeNull();
  });

  it("in Albums, only once every album is there to be the one meant", async () => {
    let second = (_: unknown) => {};
    api.libraryAlbums
      .mockResolvedValueOnce({ items: [{ ...album(1), title: "Paranoia" }], total: 2 })
      .mockReturnValueOnce(new Promise((resolve) => (second = resolve)));
    render(LocalAlbums, { nav: fakeNav() });
    await screen.findByText("Paranoia");
    await fireEvent.input(screen.getByRole("combobox"), { target: { value: "paranoid" } });
    await waitFor(() => expect(api.libraryAlbums).toHaveBeenCalledTimes(2));
    expect(screen.queryByText(/Showing results for/)).toBeNull();
    second({ items: [{ ...album(2), title: "Paranoid" }], total: 2 });
    await screen.findByText("Paranoid");
    expect(screen.queryByText("Paranoia")).toBeNull();
    expect(screen.queryByText(/Showing results for/)).toBeNull();
    await fireEvent.input(screen.getByRole("combobox"), { target: { value: "parranoid" } });
    expect(said()).toBe("Showing results for Paranoid");
  });

  it("in Artists", async () => {
    api.libraryArtists.mockResolvedValue({
      items: [{ artist: "local:a1", name: "Metallica" }, { artist: "local:a2", name: "Kansas" }],
      total: 2,
    });
    const { container } = render(LocalArtists, { nav: fakeNav(), toasts });
    await screen.findAllByText("Kansas");
    await fireEvent.input(screen.getByRole("combobox"), { target: { value: "metalica" } });
    expect(said()).toBe("Showing results for Metallica");
    expect([...container.querySelectorAll("button.row .nm")].map((name) => name.textContent)).toEqual(["Metallica"]);
  });
});

describe("Local tracks by genre", () => {
  const show = (genres?: string[]) => {
    api.libraryTracks.mockResolvedValue({ items: [track(1)], total: 1 });
    api.libraryGenres.mockResolvedValue([
      { name: "Jazz", tracks: 2, albums: 1 },
      { name: "Rock", tracks: 5, albums: 2 },
    ]);
    const nav = { ...fakeNav(), replace: vi.fn() } as unknown as Nav & { replace: ReturnType<typeof vi.fn> };
    const view = render(LocalTracks, { genres, nav, player: fakePlayer(), favorites: fakeFavorites(), toasts });
    return { nav, view };
  };
  const asked = () => api.libraryTracks.mock.calls.map(([, query]) => query.genres);

  it("asks the library for the route's genres, shows them as tags, and offers what goes with them", async () => {
    show(["Rock", "Pop"]);
    await screen.findByText("Song 1");
    expect(asked()).toEqual([["Rock", "Pop"]]);
    expect(api.libraryGenres).toHaveBeenLastCalledWith("local", ["Rock", "Pop"]);
    expect(screen.getByRole("button", { name: t("filter.removeGenre", { genre: "Pop" }) })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("artist.playAll") }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalled());
  });

  it("writes a picked genre into the route, and reads the list again when the route changes", async () => {
    const { nav, view } = show();
    await screen.findByText("Song 1");
    expect(asked()).toEqual([undefined]);
    const field = screen.getByRole("combobox");
    await fireEvent.focus(field);
    await fireEvent.input(field, { target: { value: "ro" } });
    await screen.findByRole("option", { name: /Rock/ });
    await fireEvent.keyDown(field, { key: "Tab" });
    expect(nav.replace).toHaveBeenLastCalledWith({ name: "local-tracks", genres: ["Rock"] });
    await view.rerender({ genres: ["Rock"] });
    await waitFor(() => expect(asked()).toEqual([undefined, ["Rock"]]));
    await fireEvent.click(screen.getByRole("button", { name: t("filter.removeGenre", { genre: "Rock" }) }));
    expect(nav.replace).toHaveBeenLastCalledWith({ name: "local-tracks" });
  });
});

describe("Local albums and artists by genre", () => {
  const replacingNav = () => ({ ...fakeNav(), replace: vi.fn() }) as unknown as Nav & { replace: ReturnType<typeof vi.fn> };
  const offered = () => screen.queryAllByRole("option").map((option) => option.textContent?.replace(/\s+/g, " ").trim());

  beforeEach(() => {
    api.libraryGenres.mockResolvedValue([
      { name: "Hard Rock", tracks: 9, albums: 4, artists: 5 },
      { name: "Jazz", tracks: 2, albums: 1, artists: 2 },
      { name: "Rock", tracks: 50, albums: 2, artists: 3 },
    ]);
  });

  it("offers the genres of the albums with their number of albums, and writes a pick into the route", async () => {
    api.libraryAlbums.mockResolvedValue({ items: [album(1)], total: 1 });
    const nav = replacingNav();
    const view = render(LocalAlbums, { nav, genres: ["Pop"] });
    await screen.findByText("Album 1");
    expect(api.libraryAlbums).toHaveBeenLastCalledWith("local", expect.objectContaining({ genres: ["Pop"] }));
    expect(api.libraryGenres).toHaveBeenLastCalledWith("local", ["Pop"]);
    const field = screen.getByRole("combobox", { name: t("albums.search") });
    await fireEvent.focus(field);
    await waitFor(() => expect(offered()).toEqual(["Hard Rock 4", "Rock 2", "Jazz 1"]));
    await fireEvent.click(screen.getByRole("option", { name: /^Rock/ }));
    expect(nav.replace).toHaveBeenLastCalledWith({ name: "local-albums", genres: ["Pop", "Rock"] });

    api.libraryAlbums.mockResolvedValue({ items: [], total: 0 });
    await view.rerender({ nav, genres: ["Pop", "Rock"] });
    await waitFor(() => expect(api.libraryAlbums).toHaveBeenLastCalledWith("local", expect.objectContaining({ genres: ["Pop", "Rock"] })));
    // Nothing has them all: that is no empty library.
    expect(await screen.findByText(/Pop.+Rock/, { selector: ".no-match" })).toBeTruthy();
    expect(screen.queryByText(t("local.empty"))).toBeNull();
  });

  it("counts the artists the page lists, and writes a removed tag into the route", async () => {
    api.libraryArtists.mockResolvedValue({ items: [{ artist: "local:a1", name: "Band" }], total: 1 });
    const nav = replacingNav();
    render(LocalArtists, { nav, toasts, genres: ["Pop"] });
    await screen.findAllByText("Band");
    expect(api.libraryArtists).toHaveBeenLastCalledWith("local", expect.objectContaining({ genres: ["Pop"] }));
    await fireEvent.focus(screen.getByRole("combobox", { name: t("profiles.search") }));
    await waitFor(() => expect(offered()).toEqual(["Hard Rock 5", "Rock 3", "Jazz 2"]));
    await fireEvent.click(screen.getByRole("button", { name: t("filter.removeGenre", { genre: "Pop" }) }));
    expect(nav.replace).toHaveBeenLastCalledWith({ name: "local-artists" });
  });

  it("reads the genres again once the tag editor has saved", async () => {
    let saved = () => {};
    const onSaved = vi.spyOn(tagEditor, "onSaved").mockImplementation((listener) => {
      saved = () => listener({} as never);
      return () => true;
    });
    api.libraryAlbums.mockResolvedValue({ items: [album(1)], total: 1 });
    render(LocalAlbums, { nav: replacingNav() });
    await screen.findByText("Album 1");
    const asked = api.libraryGenres.mock.calls.length;
    saved();
    await waitFor(() => expect(api.libraryGenres.mock.calls.length).toBe(asked + 1));
    onSaved.mockRestore();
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