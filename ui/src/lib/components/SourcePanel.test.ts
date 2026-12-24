// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { AlbumSummary, SearchHits, TrackSummary } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { sourceBlock, type BlockKind } from "../searchBlocks";
import type { PanelData } from "../searchTabs";
import { fakePlayer } from "../test/fakes";
import type { Toasts } from "../toasts.svelte";
import SourcePanel from "./SourcePanel.svelte";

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
});

afterEach(cleanup);

/// Local rows: a track is a summary already, so the tests build summaries.
function tracks(count: number): TrackSummary[] {
  return Array.from({ length: count }, (_, i): TrackSummary => ({
    track: `local:tr${i + 1}`,
    title: `Song ${i + 1}`,
    artist: "AC/DC",
    duration_secs: 200,
    available: true,
  }));
}

const album: AlbumSummary = { album: "local:al1", title: "Back In Black", artist: "AC/DC", compilation: false };

function hits(trackCount: number): SearchHits {
  return { tracks: tracks(trackCount), albums: [album], artists: [], genres: [] };
}

function panel(overrides: Partial<PanelData>): PanelData {
  return { notice: null, block: null, busy: false, error: "", ...overrides };
}

function setup(data: PanelData, props: { kind?: BlockKind; compact?: boolean; name?: string; onSetUp?: () => void } = {}) {
  const nav = { goto: vi.fn(), route: { name: "explore" } } as unknown as Nav;
  const onKind = vi.fn();
  const onPlay = vi.fn();
  const onRetry = vi.fn();
  render(SourcePanel, {
    name: props.name ?? "Local",
    data,
    query: "ac dc",
    kind: props.kind ?? "all",
    compact: props.compact ?? false,
    onKind,
    onPlay,
    onRetry,
    onSetUp: props.onSetUp,
    nav,
    player: fakePlayer(),
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    playlistActions: { openPicker: vi.fn() } as unknown as PlaylistActions,
    toasts: { show: vi.fn() } as unknown as Toasts,
  });
  return { nav, onKind, onPlay, onRetry };
}

describe("SourcePanel states", () => {
  it("shows a source's state in place of results when it cannot answer", () => {
    setup(panel({ notice: { kind: "unavailable" } }));
    expect(screen.getByText("Drive not connected")).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Tracks" })).toBeNull();
  });

  it("names a signed-out source", () => {
    setup(panel({ notice: { kind: "signedOut" } }), { name: "TIDAL" });
    expect(screen.getByText("TIDAL is signed out.")).toBeTruthy();
  });

  it("offers set-up for a source that was never configured", async () => {
    const onSetUp = vi.fn();
    setup(panel({ notice: { kind: "needsSetup" } }), { onSetUp });
    expect(screen.getByText("Local is not set up yet.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Set up Local" }));
    expect(onSetUp).toHaveBeenCalledOnce();
  });

  it("shows a failed answer's message, and Retry asks again", async () => {
    const { onRetry } = setup(panel({ error: "The library is still opening." }));
    expect(screen.getByText(/still opening/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /retry/i }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it("says it is searching while an answer is asked and nothing has landed", () => {
    setup(panel({ busy: true }));
    expect(screen.getByText("Searching…")).toBeTruthy();
  });

  it("says when an answer is empty, and names the query", () => {
    setup(panel({ block: sourceBlock({ tracks: [], albums: [], artists: [], genres: [] }) }));
    expect(screen.getByText("No results for “ac dc”")).toBeTruthy();
  });
});

describe("SourcePanel corrections", () => {
  it("says what the results are for when it is not what was typed", () => {
    setup(panel({ block: sourceBlock({ ...hits(2), corrected: "Metallica" }) }));
    expect(screen.getByRole("status").textContent).toBe("Showing results for Metallica");
    expect(screen.getByText("Song 1")).toBeTruthy();
  });

  it("says nothing over an answer to the query itself", () => {
    setup(panel({ block: sourceBlock(hits(2)) }));
    expect(screen.queryByText(/Showing results for/)).toBeNull();
  });
});

describe("SourcePanel genres", () => {
  const genres = Array.from({ length: 10 }, (_, i) => ({ name: `Rock ${i}`, tracks: 100 - i, albums: 1 }));

  it("shows the genres that have the word, each opening its songs, and the rest on request", async () => {
    const { nav } = setup(panel({ block: sourceBlock({ ...hits(1), genres }) }));
    expect(screen.getAllByRole("button", { name: /^Rock \d/ })).toHaveLength(8);
    await fireEvent.click(screen.getByRole("button", { name: "Rock 1 99" }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-tracks", genres: ["Rock 1"] });
    await fireEvent.click(screen.getByRole("button", { name: "2 more" }));
    expect(screen.getAllByRole("button", { name: /^Rock \d/ })).toHaveLength(10);
  });

  it("is an answer of its own when no song has the word in its name", () => {
    setup(panel({ block: sourceBlock({ tracks: [], albums: [], artists: [], genres: genres.slice(0, 1) }) }));
    expect(screen.queryByText("No results for “ac dc”")).toBeNull();
    expect(screen.getByRole("heading", { name: "Genres" })).toBeTruthy();
  });
});

describe("SourcePanel results", () => {
  it("shows a source's tracks, and an album opens its page by its ref", async () => {
    const { nav } = setup(panel({ block: sourceBlock(hits(3)) }));
    expect(screen.getByText("Song 1")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /No artwork Back In Black/ }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "album", id: "local:al1" });
  });

  it("shuffles or plays the whole block from its own buttons", async () => {
    const { onPlay } = setup(panel({ block: sourceBlock(hits(3)) }));
    await fireEvent.click(screen.getByRole("button", { name: "Shuffle" }));
    expect(onPlay).toHaveBeenLastCalledWith(undefined, true);
    await fireEvent.click(screen.getByRole("button", { name: "Play all" }));
    expect(onPlay).toHaveBeenLastCalledWith(undefined, false);
  });

  it("previews five tracks in a Top block, and See all opens the tracks", async () => {
    const { onKind } = setup(panel({ block: sourceBlock(hits(8)) }), { compact: true });
    expect(screen.getByText("Song 5")).toBeTruthy();
    expect(screen.queryByText("Song 6")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "See all tracks" }));
    expect(onKind).toHaveBeenCalledWith("tracks");
  });

  it("shows a single type's whole list when the tab asks for it", () => {
    setup(panel({ block: sourceBlock(hits(8)) }), { kind: "tracks" });
    expect(screen.getByText("Song 8")).toBeTruthy();
  });

  it("says so when the chosen type has no rows", () => {
    setup(panel({ block: sourceBlock({ tracks: tracks(2), albums: [], artists: [], genres: [] }) }), { kind: "albums" });
    expect(screen.getByText("No albums for “ac dc”")).toBeTruthy();
  });
});
