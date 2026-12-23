// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import type { AlbumSummary, SearchHits, TrackSummary } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Nav } from "../nav.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import { sourceBlock } from "../searchBlocks";
import type { PanelData } from "../searchTabs";
import { fakePlayer } from "../test/fakes";
import type { Toasts } from "../toasts.svelte";
import SearchTopView from "./SearchTopView.svelte";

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
const hits: SearchHits = { tracks: tracks(2), albums: [album], artists: [], genres: [] };

function panel(overrides: Partial<PanelData>): PanelData {
  return { notice: null, block: null, busy: false, error: "", ...overrides };
}

function setup(blocks: { key: string; label: string; data: PanelData }[]) {
  const onOpen = vi.fn();
  const onRetry = vi.fn();
  const onPlay = vi.fn();
  render(SearchTopView, {
    blocks: blocks.map((block) => ({
      ...block,
      icon: block.key === "tidal" ? ("tidal" as const) : ("hard-drive" as const),
      tone: block.key,
    })),
    query: "ac dc",
    onOpen,
    onPlay,
    onRetry,
    onSetUp: () => undefined,
    nav: { goto: vi.fn(), route: { name: "explore" } } as unknown as Nav,
    player: fakePlayer(),
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    playlistActions: { openPicker: vi.fn() } as unknown as PlaylistActions,
    toasts: { show: vi.fn() } as unknown as Toasts,
  });
  return { onOpen, onRetry, onPlay };
}

describe("SearchTopView", () => {
  it("shows one source's failure in its own block, beside the other source's results", () => {
    setup([
      { key: "tidal", label: "TIDAL", data: panel({ block: sourceBlock(hits) }) },
      { key: "local", label: "Local", data: panel({ error: "The library is still opening." }) },
    ]);
    const tidal = screen.getByRole("region", { name: "TIDAL" });
    const local = screen.getByRole("region", { name: "Local" });
    expect(within(tidal).getByText("Song 1")).toBeTruthy();
    expect(within(local).getByText(/still opening/)).toBeTruthy();
    expect(within(local).queryByText("Song 1")).toBeNull();
  });

  it("heads each block with its source's mark in the source's colour", () => {
    setup([
      { key: "tidal", label: "TIDAL", data: panel({ block: sourceBlock(hits) }) },
      { key: "local", label: "Local", data: panel({ block: sourceBlock(hits) }) },
    ]);
    const heading = screen.getByRole("heading", { name: "TIDAL" });
    expect(heading.querySelector('[data-source-tone="tidal"] svg')).toBeTruthy();
    const local = screen.getByRole("heading", { name: "Local" });
    expect(local.querySelector('[data-source-tone="local"] svg')).toBeTruthy();
  });

  it("names a source that cannot answer in its block", () => {
    setup([{ key: "tidal", label: "TIDAL", data: panel({ notice: { kind: "signedOut" } }) }]);
    expect(screen.getByText("TIDAL is signed out.")).toBeTruthy();
  });

  it("opens a source's tab from its block's See all", async () => {
    const { onOpen } = setup([{ key: "local", label: "Local", data: panel({ block: sourceBlock(hits) }) }]);
    await fireEvent.click(screen.getByRole("button", { name: "See all in Local" }));
    expect(onOpen).toHaveBeenCalledWith("local", "all");
  });

  it("says so when no enabled source can search", () => {
    setup([]);
    expect(screen.getByText("No source can search right now.")).toBeTruthy();
  });
});
