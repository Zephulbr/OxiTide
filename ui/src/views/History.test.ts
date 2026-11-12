// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { HistoryEntry, HistoryPage } from "../lib/api";
import { api } from "../lib/api";
import type { Nav } from "../lib/nav.svelte";
import { fakePlayer } from "../lib/test/fakes";
import History from "./History.svelte";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      getHistoryPage: vi.fn(),
      getStats: vi.fn(),
      playTracks: vi.fn(async () => {}),
      getTrack: vi.fn(),
      getTrackFlags: vi.fn(),
    },
  };
});

beforeAll(() => {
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

const localEntry: HistoryEntry = {
  track_id: "local:f3k9a",
  title: "Local Song",
  artist: "Me",
  album: "Files",
  duration_secs: 90,
  cover: null,
  started_at: Math.floor(Date.now() / 1000) - 60,
  listened_ms: 90_000,
  completed: true,
};

const page = (items: HistoryEntry[]): HistoryPage => ({
  items,
  total: items.length,
  offset: 0,
  limit: 100,
});

const nav = { goto: vi.fn(), replace: vi.fn(), route: { name: "history", tab: "recent" } } as unknown as Nav;

function props() {
  return {
    nav,
    player: fakePlayer(),
    toasts: { show: vi.fn(), toasts: [], dismiss: vi.fn() },
    tab: "recent" as const,
  } as never;
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.getHistoryPage).mockResolvedValue(page([localEntry]));
});

describe("History", () => {
  it("renders a record from another source without TIDAL name links", async () => {
    render(History, props());

    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
    expect(screen.getByText("Me")).toBeTruthy();
    expect(screen.getByText("Files")).toBeTruthy();
    // A ref TIDAL cannot resolve gets no name links; the names stay text.
    expect(screen.queryAllByRole("link")).toHaveLength(0);
  });

  it("plays a record from another source through the shared queue", async () => {
    render(History, props());
    await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());

    await fireEvent.click(screen.getByRole("button", { name: /Local Song/ }));

    await waitFor(() => expect(api.playTracks).toHaveBeenCalled());
    expect(api.playTracks).toHaveBeenCalledWith(
      [expect.objectContaining({ track_id: "local:f3k9a", title: "Local Song" })],
      0,
    );
    expect(api.getTrack).not.toHaveBeenCalled();
    expect(api.getTrackFlags).not.toHaveBeenCalled();
  });
});
