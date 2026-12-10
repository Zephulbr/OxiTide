// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { homeSearch } from "../lib/homeSearch.svelte";
import type { Nav } from "../lib/nav.svelte";
import { sources } from "../lib/sources.svelte";
import { searchHistory } from "../lib/searchHistory.svelte";
import { searchScope } from "../lib/searchScope.svelte";
import type { Toasts } from "../lib/toasts.svelte";
import { fakePlayer } from "../lib/test/fakes";
import Home from "./Home.svelte";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  const api = new Proxy(
    {},
    {
      get: (_target, name) => {
        const item = (id: string, type: string) => ({
          id,
          title: `T${id}`,
          subtitle: "S",
          item_type: type,
          artwork: null,
        });
        const section = (title: string, type: string) => ({
          title,
          kind: "HORIZONTAL_LIST",
          items: [item(`${title}1`, type), item(`${title}2`, type)],
        });
        if (name === "getHome") return async () => [section("Editorial", "ALBUM")];
        if (name === "getForYou") return async () => [section("Mixes", "MIX")];
        if (name === "getUserPlaylists")
          return async () => [{ uuid: "p1", title: "Mine", numberOfTracks: 3, image: null, squareImage: null }];
        if (name === "getFeed")
          return async () => [{ id: 9, title: "New", subtitle: "A", artists: [], seen: false, releaseType: "ALBUM" }];
        if (name === "getHistoryPage") return async () => ({ items: [], total: 0 });
        if (name === "getHomeExtras")
          return async () => ({
            rewind: {
              title: "Rewind 2026",
              url: "https://rewind.tidal.com/2026/00000000-0000-4000-8000-000000000000",
              year: 2026,
              artwork: null,
            },
            // "Mixes1" is also in the For You feed: it shows here only.
            history: [item("Mixes1", "MIX"), { ...item("y26", "MIX"), title: "2026" }],
          });
        return async () => [];
      },
    },
  );
  return { ...actual, api };
});

const openUrl = vi.hoisted(() => vi.fn(async (_url: string) => {}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl }));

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

describe("Home reveal", () => {
  it("leaves the pending state once the personal sources settle", async () => {
    // Home waits for the source list before it asks anything; this is a TIDAL-only one.
    sources.apply([
      {
        key: "tidal",
        kind: "tidal",
        name: "TIDAL",
        state: "ready",
        activity: { kind: "none" },
        caps: { search: true, library: true, favorites: true, lyrics: true, artwork: true, tag_editing: false },
      },
    ]);
    render(Home, {
      nav: { goto: vi.fn() } as unknown as Nav,
      player: fakePlayer(),
      toasts: { show: vi.fn() } as unknown as Toasts,
    });
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull(), { timeout: 1000 });
    expect(screen.getByText("Made for you")).toBeTruthy();
    expect(screen.getByText("From TIDAL")).toBeTruthy();
  });
});

describe("Home's TIDAL Rewind and listening history", () => {
  function renderHome() {
    const goto = vi.fn();
    render(Home, {
      nav: { goto } as unknown as Nav,
      player: fakePlayer(),
      toasts: { show: vi.fn() } as unknown as Toasts,
    });
    return goto;
  }

  it("opens Rewind in the browser", async () => {
    renderHome();
    const card = await screen.findByRole("button", { name: "Open Rewind 2026 in your browser" });
    expect(card.textContent).toContain("Rewind 2026");
    await fireEvent.click(card);
    expect(openUrl).toHaveBeenCalledWith("https://rewind.tidal.com/2026/00000000-0000-4000-8000-000000000000");
  });

  it("shows the history mixes once, with a See all page", async () => {
    const goto = renderHome();
    await screen.findByText("Your listening history");
    expect(screen.getByText("2026")).toBeTruthy();
    // Shared with the For You feed, but drawn in the history row only.
    expect(screen.getAllByText("TMixes1")).toHaveLength(1);
    expect(screen.getByText("TMixes2")).toBeTruthy();
    const shelf = screen.getByText("Your listening history").closest("section")!;
    // "See all", as Home's other rows (1.x's Home says "View all").
    const seeAll = [...shelf.querySelectorAll("button")].find((b) => b.textContent?.trim() === "See all")!;
    await fireEvent.click(seeAll);
    expect(goto).toHaveBeenCalledWith({
      name: "section",
      source: "listeningHistory",
      title: "Your listening history",
    });
  });
});

describe("Home search field", () => {
  function renderHome() {
    const goto = vi.fn();
    render(Home, {
      nav: { goto } as unknown as Nav,
      player: fakePlayer(),
      toasts: { show: vi.fn() } as unknown as Toasts,
    });
    return goto;
  }

  it("opens Explore with the submitted query", async () => {
    const goto = renderHome();
    const field = screen.getByRole("combobox");
    await fireEvent.input(field, { target: { value: "  daft punk " } });
    await fireEvent.keyDown(field, { key: "Enter" });
    // The launcher searches the scope picked last (UP-D1); none picked is All.
    expect(goto).toHaveBeenCalledWith({ name: "explore", q: "daft punk", scope: "all" });
  });

  it("does nothing on a blank Enter", async () => {
    const goto = renderHome();
    const field = screen.getByRole("combobox");
    await fireEvent.input(field, { target: { value: "   " } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(goto).not.toHaveBeenCalled();
  });

  it("opens Explore from a picked recent search", async () => {
    searchHistory().record("Bonobo");
    const goto = renderHome();
    const field = screen.getByRole("combobox");
    await fireEvent.focus(field);
    await fireEvent.click(screen.getByRole("option", { name: /Bonobo/ }));
    expect(goto).toHaveBeenCalledWith({ name: "explore", q: "Bonobo", scope: "all" });
  });

  it("picks its scope inside the field when two sources search, and searches it", async () => {
    const caps = { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false };
    const source = (key: "tidal" | "local", name: string, state: "ready" | "needs_setup" = "ready") =>
      ({ key, kind: key, name, state, activity: { kind: "none" }, caps }) as const;
    // Local not set up yet still searches (it says so on Explore), and Home shows
    // none of its rows, so this stays a search-field test.
    sources.apply([source("tidal", "TIDAL"), source("local", "Local", "needs_setup")]);
    try {
      const goto = renderHome();
      const group = screen.getByRole("group", { name: "Search by source" });
      // Inside the field, after the input.
      expect(group.closest(".search-bar")).toBe(screen.getByRole("combobox").closest(".search-bar"));
      const local = screen.getByRole("button", { name: "Local" });
      expect(local.getAttribute("aria-pressed")).toBe("false");
      await fireEvent.click(local);
      expect(local.getAttribute("aria-pressed")).toBe("true");
      const field = screen.getByRole("combobox");
      expect(field.getAttribute("placeholder")).toBe("Search Local");
      expect(document.querySelector(".search-bar")?.getAttribute("data-source-tone")).toBe("local");
      await fireEvent.input(field, { target: { value: "air" } });
      await fireEvent.keyDown(field, { key: "Enter" });
      expect(goto).toHaveBeenCalledWith({ name: "explore", q: "air", scope: "local" });
    } finally {
      searchScope.reset();
      sources.apply([{ ...source("tidal", "TIDAL") }]);
    }
  });

  it("has no scope switch while only one source searches", () => {
    renderHome();
    expect(screen.queryByRole("group", { name: "Search by source" })).toBeNull();
  });

  it("is hidden when turned off in Settings", () => {
    homeSearch().setShown(false);
    try {
      renderHome();
      expect(screen.queryByRole("combobox")).toBeNull();
    } finally {
      homeSearch().setShown(true);
    }
  });
});
