// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { HistoryEntry, HistoryPage } from "../lib/api";
import { api } from "../lib/api";
import { systemClock } from "../lib/clock.svelte";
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

  it.each([
    [null, "4:00 PM"],
    ["h24", "16:00"],
    ["h12", "4:00 PM"],
  ] as const)("writes each play's time on the system's clock: %s", async (choice, shown) => {
    const clock = vi.spyOn(systemClock, "choice", "get").mockReturnValue(choice);
    try {
      const today = new Date();
      today.setHours(16, 0, 0, 0);
      vi.mocked(api.getHistoryPage).mockResolvedValue(
        page([{ ...localEntry, started_at: today.getTime() / 1000 }]),
      );
      render(History, props());
      await waitFor(() => expect(screen.getByText("Local Song")).toBeTruthy());
      expect(document.querySelector(".when")?.textContent?.replace(/\s/g, " ")).toBe(shown);
    } finally {
      clock.mockRestore();
    }
  });

  it.each([
    [null, "peak around 16:00", "00,06,12,18,24"],
    ["h24", "peak around 16:00", "00,06,12,18,24"],
    ["h12", "peak around 4:00 PM", "12 AM,6 AM,12 PM,6 PM,12 AM"],
  ] as const)("writes the stats' hours on the system's clock: %s", async (choice, peak, marks) => {
    const clock = vi.spyOn(systemClock, "choice", "get").mockReturnValue(choice);
    try {
      vi.mocked(api.getStats).mockResolvedValue({
        total_listened_ms: 60_000,
        listened_ms_7d: 0,
        listened_ms_30d: 0,
        total_plays: 3,
        plays_7d: 0,
        plays_30d: 0,
        top_artists: [],
        top_tracks: [],
        top_albums: [],
        daily: [],
        hourly: Array.from({ length: 24 }, (_, hour) => (hour === 16 ? 3 : 0)),
        weekdays: [3, 0, 0, 0, 0, 0, 0],
        distinct_tracks: 1,
        distinct_artists: 1,
        distinct_albums: 1,
        completed_plays: 3,
        current_streak_days: 1,
        longest_streak_days: 1,
      });
      render(History, { ...(props() as object), tab: "stats" } as never);
      await waitFor(() => expect(document.querySelector(".hours-axis")).toBeTruthy());
      const plain = (text: string | null | undefined) => text?.replace(/\s/g, " ") ?? "";
      expect(plain(document.querySelector(".rhythm .sub")?.textContent)).toContain(peak);
      expect([...document.querySelectorAll(".hours-axis span")].map((el) => plain(el.textContent)).join()).toBe(marks);
      // The 17th bar's tooltip.
      expect(plain(document.querySelectorAll(".hours .bar")[16].getAttribute("title"))).toContain(
        peak.replace("peak around ", ""),
      );
    } finally {
      clock.mockRestore();
    }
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
