// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { menu } from "../menu.svelte";
import type { Favorites } from "../favorites.svelte";
import type { Toasts } from "../toasts.svelte";
import type { TrackView } from "../trackView.svelte";
import type { Track } from "../api";
import type { Nav } from "../nav.svelte";
import { trackRowFromTidal, type TrackRow } from "../rows";
import TrackTable from "./TrackTable.svelte";

vi.mock("../api", () => ({
  api: { playTracks: vi.fn(), queueAdd: vi.fn(async () => {}), queuePlayNext: vi.fn(async () => {}),getTrackFlags: vi.fn(async () => []) },
}));

// jsdom has no ResizeObserver; `bind:clientHeight` only needs it to exist.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

afterEach(cleanup);

/// A TIDAL track as a row, as the views hand it to the table.
function track(id: number): TrackRow {
  return trackRowFromTidal({
    id,
    title: `Track ${id}`,
    duration: 200 + id,
    artists: [{ id: 10, name: "Artist" }],
    album: { id: 20, title: "Album", cover: null },
    trackNumber: id,
    volumeNumber: 1,
    explicit: false,
  } as Track);
}

function setup(overrides: Partial<TrackView> = {}) {
  const rows = [track(1), track(2), track(3)];
  const view = {
    filter: "",
    levels: [{ key: "title", dir: "asc" }],
    engaged: true,
    preparing: false,
    error: "",
    items: rows,
    setFilter: vi.fn(),
    toggleSort: vi.fn(),
    addSort: vi.fn(),
    flipSort: vi.fn(),
    removeSort: vi.fn(),
    moveSort: vi.fn(),
    clearSort: vi.fn(),
    retry: vi.fn(),
    sourceIndex: (index: number) => index,
    ...overrides,
  } as unknown as TrackView;
  const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
  const toasts = { show: vi.fn() } as unknown as Toasts;
  const onPlay = vi.fn();
  render(TrackTable, { view, favorites, toasts, onPlay, kind });
  return { rows, onPlay, view };
}

let kind: "favorites" | "playlist" | "album" | "artist" | "mix" | "search" = "search";

beforeEach(() => {
  kind = "search";
});

beforeEach(() => {
  vi.clearAllMocks();
});

describe("TrackTable semantics", () => {
  it("marks the sorted column with aria-sort and scopes the headers", () => {
    setup();
    const title = document.querySelector('th[aria-sort="ascending"]');
    expect(title?.textContent).toContain("Title");
    expect(document.querySelectorAll('thead th[scope="col"]').length).toBeGreaterThan(5);
  });

  it("splits a fill table's header out of the scroller, as one ARIA table", () => {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [track(1), track(2)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    render(TrackTable, { view, favorites, toasts, fill: true, onAddToPlaylist: vi.fn() });

    const frame = document.querySelector<HTMLElement>('.table-frame[role="table"]');
    expect(frame?.getAttribute("aria-label")).toBe("Tracks");
    expect(frame?.style.getPropertyValue("--actions")).toBe("3");
    // The header is not inside the masked scroller.
    expect(document.querySelector(".table-scroll thead")).toBeNull();
    const heads = frame!.querySelectorAll('.table-head th[role="columnheader"]');
    expect(heads.length).toBeGreaterThan(5);
    // Both tables size from the same columns, one per header cell.
    for (const colgroup of frame!.querySelectorAll("colgroup")) {
      expect(colgroup.children).toHaveLength(heads.length);
    }
    const rows = frame!.querySelectorAll('.table-scroll tr.row[role="row"]');
    expect(rows).toHaveLength(2);
    expect(rows[0].querySelectorAll('td[role="cell"]')).toHaveLength(heads.length);
    for (const table of frame!.querySelectorAll("table")) {
      expect(table.getAttribute("role")).toBe("presentation");
    }
  });

  it("splits the header out of a capped table too, fading its rows like fill mode", () => {
    setup();
    const frame = document.querySelector<HTMLElement>('.table-frame[role="table"]');
    expect(frame).not.toBeNull();
    expect(frame!.classList.contains("fill")).toBe(false);
    expect(frame!.querySelector(".table-head thead")).not.toBeNull();
    const scroll = frame!.querySelector<HTMLElement>(".table-scroll")!;
    expect(scroll.classList.contains("edge-fade")).toBe(true);
    expect(scroll.querySelector("thead")).toBeNull();
    expect(document.querySelector(".head-frost")).toBeNull();
  });

  it("swaps the playing row's number for the now-playing mark", () => {
    const view = {
      filter: "", levels: [{ key: "title", dir: "asc" }], engaged: true, preparing: false, error: "",
      items: [track(1), track(2)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    render(TrackTable, { view, favorites, toasts, onPlay: vi.fn(), playingTrackId: "tidal:2", playbackRunning: true });

    const cells = document.querySelectorAll("tbody tr.row td.num-cell");
    expect(cells[0].textContent?.trim()).toBe("1");
    expect(cells[1].querySelector('[role="img"]')?.getAttribute("aria-label")).toBe("Now playing");
  });

  it("marks the playing row on its cover in a compact list (no number column)", () => {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [track(1), track(2)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    render(TrackTable, { view, favorites, toasts, compact: true, onPlay: vi.fn(), playingTrackId: "tidal:2", playbackRunning: false });

    expect(document.querySelector("td.num-cell")).toBeNull();
    const thumbs = document.querySelectorAll("tbody tr.row button.thumb");
    expect(thumbs[0].querySelector(".thumb-mark")).toBeNull();
    expect(thumbs[1].querySelector('.thumb-mark [role="img"]')?.getAttribute("aria-label")).toBe("Paused");
  });

  it("offers 'Now playing' only when the playing track is listed and scrolls to it", async () => {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [track(1), track(2), track(3)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    const scrollTo = vi.fn();
    const original = HTMLElement.prototype.scrollTo;
    HTMLElement.prototype.scrollTo = scrollTo;
    try {
      const { rerender } = render(TrackTable, { view, favorites, toasts, playingTrackId: "tidal:9" });
      expect(document.querySelector("button.locate")).toBeNull();

      await rerender({ view, favorites, toasts, playingTrackId: "tidal:3" });
      await fireEvent.click(document.querySelector<HTMLButtonElement>("button.locate")!);
      expect(scrollTo).toHaveBeenCalledTimes(1);
      expect(scrollTo.mock.calls[0][0].top).toBeGreaterThan(0);
    } finally {
      HTMLElement.prototype.scrollTo = original;
    }
  });

  it("follows the playing track after a double-click on 'Now playing'", async () => {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [track(1), track(2), track(3)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    const scrollTo = vi.fn();
    const original = HTMLElement.prototype.scrollTo;
    HTMLElement.prototype.scrollTo = scrollTo;
    try {
      const { rerender } = render(TrackTable, { view, favorites, toasts, playingTrackId: "tidal:2" });
      // Without following, a track change does not scroll.
      await rerender({ view, favorites, toasts, playingTrackId: "tidal:3" });
      expect(scrollTo).not.toHaveBeenCalled();

      const button = document.querySelector<HTMLButtonElement>("button.locate")!;
      await fireEvent.dblClick(button);
      expect(button.getAttribute("aria-pressed")).toBe("true");
      expect(button.textContent).toContain("Following");
      scrollTo.mockClear();

      await rerender({ view, favorites, toasts, playingTrackId: "tidal:2" });
      expect(scrollTo).toHaveBeenCalledTimes(1);

      await fireEvent.dblClick(button);
      expect(button.getAttribute("aria-pressed")).toBe("false");
      scrollTo.mockClear();
      await rerender({ view, favorites, toasts, playingTrackId: "tidal:3" });
      expect(scrollTo).not.toHaveBeenCalled();
    } finally {
      HTMLElement.prototype.scrollTo = original;
    }
  });

  it("labels virtualized rows with their index in the full list", () => {
    setup();
    const rows = document.querySelectorAll<HTMLTableRowElement>("tbody tr.row");
    expect(rows).toHaveLength(3);
    expect(rows[0].getAttribute("aria-rowindex")).toBe("2");
    expect(rows[2].getAttribute("aria-rowindex")).toBe("4");
    expect(document.querySelector('[role="table"]')?.getAttribute("aria-rowcount")).toBe("4");
  });

  it("keeps exactly one tab stop and moves it with arrows, Home, and End", async () => {
    setup();
    const rows = document.querySelectorAll<HTMLTableRowElement>("tbody tr.row");
    expect([...rows].map((row) => row.tabIndex)).toEqual([0, -1, -1]);

    rows[0].focus();
    await fireEvent.keyDown(rows[0], { key: "ArrowDown" });
    await waitFor(() => expect(document.activeElement).toBe(rows[1]));
    expect([...rows].map((row) => row.tabIndex)).toEqual([-1, 0, -1]);

    await fireEvent.keyDown(rows[1], { key: "End" });
    await waitFor(() => expect(document.activeElement).toBe(rows[2]));

    await fireEvent.keyDown(rows[2], { key: "Home" });
    await waitFor(() => expect(document.activeElement).toBe(rows[0]));
  });

  /// Issue #7: a play waiting for its list (Tracks loading) used to disable
  /// every row until it started.
  it("keeps the rows playable while a play waits", async () => {
    const { onPlay } = setup();
    onPlay.mockImplementation(() => new Promise(() => {}));
    const thumbs = document.querySelectorAll<HTMLButtonElement>("tbody button.thumb");

    await fireEvent.click(thumbs[0]);
    expect(thumbs[1].disabled).toBe(false);
    await fireEvent.click(thumbs[1]);
    const rows = document.querySelectorAll<HTMLTableRowElement>("tbody tr.row");
    rows[2].focus();
    await fireEvent.keyDown(rows[2], { key: "Enter" });

    expect(onPlay.mock.calls.map(([index]) => index)).toEqual([0, 1, 2]);
  });

  it("plays the focused row on Enter but leaves keys on row buttons alone", async () => {
    const { onPlay } = setup();
    const rows = document.querySelectorAll<HTMLTableRowElement>("tbody tr.row");

    rows[1].focus();
    await fireEvent.keyDown(rows[1], { key: "Enter" });
    expect(onPlay).toHaveBeenCalledWith(1);

    const heart = rows[2].querySelector<HTMLButtonElement>('[aria-label="Favorite"]')!;
    await fireEvent.keyDown(heart, { key: "Enter" });
    expect(onPlay).toHaveBeenCalledTimes(1);
  });
});

describe("TrackTable name links", () => {
  function renderWithNav(route: Nav["route"]) {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [track(1)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    const toasts = { show: vi.fn() } as unknown as Toasts;
    const nav = { route, goto: vi.fn() } as unknown as Nav;
    const onPlay = vi.fn();
    render(TrackTable, { view, favorites, toasts, onPlay, nav });
    const links = [...document.querySelectorAll<HTMLElement>('tbody [role="link"]')];
    return { nav, onPlay, links };
  }

  it("links title and album to the album and the artist to the artist", async () => {
    const { nav, links } = renderWithNav({ name: "playlist", id: "p" });
    expect(links.map((l) => l.textContent)).toEqual(["Track 1", "Artist", "Album"]);
    expect(links.every((l) => l.tabIndex === -1)).toBe(true);

    await fireEvent.click(links[1]);
    expect(nav.goto).toHaveBeenCalledWith({ name: "artist", id: "tidal:10" });
    await fireEvent.click(links[0]);
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "album", id: "tidal:20" });
  });

  it("does not link the page's own album or artist", () => {
    expect(renderWithNav({ name: "album", id: "tidal:20" }).links.map((l) => l.textContent)).toEqual(["Artist"]);
    cleanup();
    expect(renderWithNav({ name: "artist", id: "tidal:10" }).links.map((l) => l.textContent)).toEqual(["Track 1", "Album"]);
  });

  it("does not play the row when a name is double-clicked", async () => {
    const { onPlay, links } = renderWithNav({ name: "playlist", id: "p" });
    await fireEvent.dblClick(links[1]);
    expect(onPlay).not.toHaveBeenCalled();
  });

  it("renders plain text without nav", () => {
    setup();
    expect(document.querySelectorAll('tbody [role="link"]')).toHaveLength(0);
  });
});

describe("TrackTable multi-level sorting", () => {
  const header = (label: string) =>
    [...document.querySelectorAll<HTMLElement>("thead th")].find((th) =>
      th.querySelector("button.sort")?.textContent?.includes(label),
    )!;

  it("offers 'then sort by' on other headers and adds the level", async () => {
    const { view } = setup();
    const artist = header("Artist");
    const plus = artist.querySelector<HTMLButtonElement>('button[aria-label="Then sort by Artist"]')!;
    await fireEvent.click(plus);
    expect(view.addSort).toHaveBeenCalledWith("artist");
    expect(header("Title").querySelector('[aria-label="Then sort by Title"]')).toBeNull();
  });

  it("adds a level on Shift+click and replaces on a plain click", async () => {
    const { view } = setup();
    const albumButton = header("Album").querySelector<HTMLButtonElement>("button.sort")!;
    await fireEvent.click(albumButton, { shiftKey: true });
    expect(view.addSort).toHaveBeenCalledWith("album");
    await fireEvent.click(albumButton);
    expect(view.toggleSort).toHaveBeenCalledWith("album");
  });

  it("shows rank badges and chips for every level", async () => {
    const { view } = setup({
      levels: [
        { key: "artist", dir: "asc" },
        { key: "title", dir: "desc" },
      ],
    });
    expect(header("Artist").querySelector(".rank")?.textContent).toBe("1");
    expect(header("Title").querySelector(".rank")?.textContent).toBe("2");
    expect(header("Artist").getAttribute("aria-sort")).toBe("ascending");
    expect(header("Title").getAttribute("aria-sort")).toBeNull();

    const chips = document.querySelectorAll<HTMLButtonElement>(".sort-bar .chip-main");
    expect([...chips].map((chip) => chip.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "1 Artist",
      "2 Title",
    ]);
    await fireEvent.click(chips[1]);
    expect(view.flipSort).toHaveBeenCalledWith(1);
    await fireEvent.keyDown(chips[1], { key: "ArrowLeft", altKey: true });
    expect(view.moveSort).toHaveBeenCalledWith(1, 0);
    await fireEvent.click(document.querySelector<HTMLButtonElement>('[aria-label="Remove Artist sort"]')!);
    expect(view.removeSort).toHaveBeenCalledWith(0);
  });

  it("shows date added in favorites, and a sorted optional column", () => {
    kind = "favorites";
    const rows = [
      { ...track(1), added: "2025-08-06T17:50:35.372+0000", popularity: 71 },
    ] as TrackRow[];
    setup({ items: rows, levels: [{ key: "popularity", dir: "desc" }] });
    const heads = [...document.querySelectorAll("thead th")].map((th) => th.textContent?.trim());
    expect(heads).toContain("Date added");
    expect(heads.some((text) => text?.startsWith("Popularity"))).toBe(true);
    expect(heads).not.toContain("Plays");
    const cells = [...document.querySelectorAll("tbody td.opt-col")].map((td) => td.textContent);
    expect(cells).toEqual(["Aug 6, 2025", "71"]);
  });

  it("does not offer date added outside favorites and playlists", () => {
    setup();
    expect(document.querySelector('[aria-label="Then sort by Date added"]')).toBeNull();
    expect([...document.querySelectorAll("thead th")].map((th) => th.textContent?.trim())).not.toContain(
      "Date added",
    );
  });
});

describe("TrackTable: row heart", () => {
  it("animates only the toggled row: unfavoriting breaks its heart, favoriting pops it", async () => {
    const rows = [track(1), track(2)];
    const view = {
      filter: "",
      levels: [],
      engaged: false,
      preparing: false,
      error: "",
      items: rows,
      sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const toggleTrack = vi.fn();
    const favorites = { hasTrack: (ref: string) => ref === "tidal:1", toggleTrack } as unknown as Favorites;
    render(TrackTable, { view, favorites, toasts: { show: vi.fn() } as unknown as Toasts });

    // Mounting never animates.
    expect(document.querySelector(".heart-ico.pop, .heart-break")).toBeNull();

    const hearts = document.querySelectorAll<HTMLButtonElement>("button.act-fav");
    await fireEvent.click(hearts[0]);
    expect(toggleTrack).toHaveBeenCalledWith("tidal:1");
    expect(hearts[0].querySelectorAll(".heart-break .half")).toHaveLength(2);
    expect(hearts[1].querySelector(".heart-break, .pop")).toBeNull();

    await fireEvent.click(hearts[1]);
    expect(hearts[1].querySelector(".heart-ico.pop")).not.toBeNull();
    expect(hearts[1].querySelector(".heart-break")).toBeNull();
    expect(hearts[0].querySelector(".heart-break")).toBeNull();
  });
});

describe("TrackTable rows from another source", () => {
  /// A local track as its source states it: refs and names, no TIDAL id.
  const localRow: TrackRow = {
    track: "local:f3k9a",
    title: "Local song",
    artist: "Local artist",
    artists: [{ ref: "local:artist-1", name: "Local artist" }],
    album: "Local album",
    album_ref: "local:album-1",
    duration_secs: 180,
    available: true,
  };

  function renderMixed(nav: Nav, onAddToPlaylist?: (row: TrackRow) => void) {
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items: [localRow, track(2)], setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    render(TrackTable, {
      view, favorites, toasts: { show: vi.fn() } as unknown as Toasts, onPlay: vi.fn(), nav, onAddToPlaylist,
    });
  }

  it("links a local row's album and artist by ref, beside a TIDAL row", async () => {
    const nav = { route: { name: "playlist", id: "p" }, goto: vi.fn() } as unknown as Nav;
    renderMixed(nav);
    expect(screen.getByText("Local song")).toBeTruthy();

    await fireEvent.click(screen.getByRole("link", { name: "Local artist" }));
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "artist", id: "local:artist-1" });
    await fireEvent.click(screen.getByRole("link", { name: "Local album" }));
    expect(nav.goto).toHaveBeenLastCalledWith({ name: "album", id: "local:album-1" });
  });

  it("shows the numbers in slots for a local row and the tier word for a compact TIDAL row (UP-D3)", () => {
    const flac = { codec: "flac", sample_rate: 96_000, bit_depth: 24, channels: 2, bitrate_kbps: null };
    const mp3 = { codec: "mp3", sample_rate: 44_100, bit_depth: null, channels: 2, bitrate_kbps: 320 };
    const items: TrackRow[] = [
      { ...localRow, format: flac },
      { ...localRow, track: "local:mp3", format: mp3 },
      { ...track(2), quality: "max" },
      { ...track(3), quality: "lossless" },
    ];
    const view = {
      filter: "", levels: [], engaged: false, preparing: false, error: "",
      items, setFilter: vi.fn(), toggleSort: vi.fn(), clearSort: vi.fn(),
      retry: vi.fn(), sourceIndex: (index: number) => index,
    } as unknown as TrackView;
    const favorites = { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites;
    render(TrackTable, {
      view, favorites, toasts: { show: vi.fn() } as unknown as Toasts, onPlay: vi.fn(),
      nav: { route: { name: "playlist", id: "p" }, goto: vi.fn() } as unknown as Nav,
    });
    const badge = (index: number) => document.querySelector<HTMLElement>(`tr.row[data-row-index="${index}"] .quality-cell .badge`)!;

    // A hi-res file: its numbers in the two slots, in the tier colour, no outline; the line is the title.
    expect(badge(0).querySelector(".rate")?.textContent).toBe("96 kHz");
    expect(badge(0).querySelector(".depth")?.textContent).toBe("24-bit");
    expect(badge(0).classList.contains("tier")).toBe(true);
    expect(badge(0).classList.contains("word")).toBe(false);
    expect(badge(0).title).toBe("FLAC · 96 kHz · 24-bit");
    // A lossy file: its bitrate in the rate slot, muted.
    expect(badge(1).querySelector(".rate")?.textContent).toBe("320 kbps");
    expect(badge(1).classList.contains("tier")).toBe(false);
    // Compact TIDAL rows: Max is an outlined word, Lossless a plain one, both in the tier colour.
    expect(badge(2).querySelector(".full")?.textContent).toBe("MAX");
    expect([...badge(2).classList]).toEqual(expect.arrayContaining(["tier", "max", "word"]));
    expect(badge(3).querySelector(".full")?.textContent).toBe("LOSSLESS");
    expect(badge(3).classList.contains("tier")).toBe(true);
    expect(badge(3).classList.contains("max")).toBe(false);
  });

  it("offers TIDAL's entries for the TIDAL row only, and the playlist button for every row", async () => {
    const onAddToPlaylist = vi.fn();
    renderMixed({ route: { name: "playlist", id: "p" }, goto: vi.fn() } as unknown as Nav, onAddToPlaylist);

    // An OxiTide playlist takes a track from any source (V2-D21); the picker decides which lists apply.
    expect(document.querySelectorAll('tr.row[data-row-index="0"] .act-playlist')).toHaveLength(1);
    expect(document.querySelectorAll('tr.row[data-row-index="1"] .act-playlist')).toHaveLength(1);
    // A local row without a format says so in its quality badge, where a TIDAL row keeps its tier.
    // (The badge holds its full and its short form; a container query shows one.)
    expect(document.querySelector('tr.row[data-row-index="0"] .quality-cell .badge .full')?.textContent).toBe("Format unknown");

    await fireEvent.contextMenu(document.querySelector<HTMLElement>('tr.row[data-row-index="0"]')!);
    const local = menu.open?.items.map((item) => item.id) ?? [];
    expect(local).toContain("play");
    expect(local).toContain("add-queue");
    expect(local).toContain("add-playlist");
    expect(local).not.toContain("radio");
    expect(local).not.toContain("later");
    // A local row has its own Info panel and its file's reveal; the rest is TIDAL's.
    expect(local).toContain("track-info");
    expect(local).toContain("show-in-folder");

    await fireEvent.contextMenu(document.querySelector<HTMLElement>('tr.row[data-row-index="1"]')!);
    const tidal = menu.open?.items.map((item) => item.id) ?? [];
    expect(tidal).toContain("add-playlist");
    expect(tidal).toContain("radio");
    expect(tidal).toContain("later");
    expect(tidal).toContain("track-info");
  });
});
