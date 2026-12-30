// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { LocalMixShelf, SourceInfo, TrackSummary } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import { REMOTE_KEY, type Remote } from "./context";
import Library from "./pages/Library.svelte";
import LocalMix from "./pages/LocalMix.svelte";
import LocalMixes from "./pages/LocalMixes.svelte";
import { hrefFor, parseHash } from "./routes";

const HASH = "aabcdefghijklmnopqrstuvwxy2";

afterEach(cleanup);

function shelf(kind: LocalMixShelf["kind"], id: string, parts: LocalMixShelf["parts"] = {}): LocalMixShelf {
  return { id, kind, parts, track_count: 12, covers: [`local:${HASH}`], artists: [] };
}

function track(n: number, patch: Partial<TrackSummary> = {}): TrackSummary {
  return {
    track: `local:t${n}`,
    title: `Song ${n}`,
    artist: "Band",
    duration_secs: 100 + n,
    available: true,
    ...patch,
  };
}

const noSound = () => vi.fn(async () => ({ shelves: [], analysed: 0, needed: 7 }));

function mount(component: Parameters<typeof render>[0], api: Partial<Record<keyof RemoteApi, unknown>>, props = {}) {
  const full = api as unknown as RemoteApi;
  const fake: Remote = { api: full, store: { state: { current: null } } as never, actions: new RemoteActions(full) };
  return render(component, { props, context: new Map([[REMOTE_KEY, fake]]) });
}

describe("the phone's mix routes", () => {
  it("builds and reads back an id with a colon, spaces, a slash and non-ASCII text", () => {
    for (const id of ["recent", "decade:1990", "genre:drum and bass", "genre:r&b/soul", "genre:ünï"]) {
      const href = hrefFor({ name: "local-mix", id });
      expect(href.startsWith("#/local/mix/")).toBe(true);
      expect(parseHash(href)).toEqual({ name: "local-mix", id });
    }
    expect(hrefFor({ name: "local-mixes" })).toBe("#/local/mixes");
    expect(parseHash("#/local/mixes")).toEqual({ name: "local-mixes" });
  });

  it("refuses a mix id too long to be one, and a mix path with no id", () => {
    expect(parseHash(`#/local/mix/${"x".repeat(256)}`)).toEqual({ name: "local-mix", id: "x".repeat(256) });
    expect(parseHash(`#/local/mix/${"x".repeat(257)}`)).toEqual({ name: "home" });
    expect(parseHash("#/local/mix")).toEqual({ name: "home" });
  });
});

describe("Library", () => {
  it("lists Local's mixes beside its albums and artists", async () => {
    const info = (key: string, state: SourceInfo["state"]): SourceInfo => ({
      key,
      kind: key === "tidal" ? "tidal" : "local",
      name: key,
      state,
      activity: { kind: "none" },
      caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
    });
    mount(Library, { getSources: vi.fn(async () => [info("tidal", "ready"), info("local", "ready")]) });
    expect(await screen.findByText("Local mixes")).toBeTruthy();
    const hrefs = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(hrefs.slice(0, 3)).toEqual(["#/local/albums", "#/local/artists", "#/local/mixes"]);
  });
});

describe("Local mixes", () => {
  it("lists the shelves worded from their kinds, each opening its mix", async () => {
    const localMixes = vi.fn(async () => [
      shelf("recent", "recent"),
      shelf("genre", "genre:drum and bass", { genre: "Drum and Bass" }),
      shelf("decade", "decade:1990", { decade: 1990 }),
    ]);
    mount(LocalMixes, { localMixes, localSoundMixes: noSound() });
    expect(await screen.findByText("Recently added")).toBeTruthy();
    expect(screen.getByText("Drum and Bass mix")).toBeTruthy();
    expect(screen.getByText("The 1990s")).toBeTruthy();
    expect(screen.getAllByText("12 tracks").length).toBe(3);
    const links = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(links).toEqual(["#/local/mix/recent", "#/local/mix/genre%3Adrum%20and%20bass", "#/local/mix/decade%3A1990"]);
    const covers = [...document.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    for (const src of covers) expect(src).toBe(`/api/art/${HASH}?s=320`);
  });

  it("says so when there is no shelf", async () => {
    mount(LocalMixes, { localMixes: vi.fn(async () => []), localSoundMixes: noSound() });
    expect(await screen.findByText("Nothing here yet.")).toBeTruthy();
  });

  it("lists the mixes by sound after the others, in the order sent", async () => {
    const localSoundMixes = vi.fn(async () => ({
      shelves: [
        shelf("similar", "similar:t9", { track: { ref: "local:t9", title: "Blue in Green", artist: "Band" } }),
        shelf("flow", "flow:calm", { band: "calm" }),
      ],
      analysed: 7,
      needed: 7,
    }));
    mount(LocalMixes, { localMixes: vi.fn(async () => [shelf("recent", "recent")]), localSoundMixes });
    expect(await screen.findByText("Similar to Blue in Green")).toBeTruthy();
    expect(screen.getByText("Calm flow")).toBeTruthy();
    const links = screen.getAllByRole("link").map((link) => link.getAttribute("href"));
    expect(links).toEqual(["#/local/mix/recent", "#/local/mix/similar%3At9", "#/local/mix/flow%3Acalm"]);
  });

  it("still lists the others when the mixes by sound cannot be read", async () => {
    mount(LocalMixes, {
      localMixes: vi.fn(async () => [shelf("recent", "recent")]),
      localSoundMixes: vi.fn(async () => Promise.reject(new Error("timeout: no answer"))),
    });
    expect(await screen.findByText("Recently added")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /retry/i })).toBeNull();
  });
});

describe("A Local mix", () => {
  const detail = (rows: TrackSummary[], total = rows.length) => ({
    mix: shelf("genre", "genre:jazz", { genre: "Jazz" }),
    items: { items: rows, total },
    reason: null,
  });

  it.each([
    ["seed_not_analysed", "This track hasn't been analysed yet. Its mix appears once it has."],
    [
      "analysis_off",
      "This track hasn't been analysed yet. Turn on “Analyse library” on the computer, and its mix appears once it has.",
    ],
    ["too_few", "Not enough tracks sound like this one yet."],
  ])("says why a similar mix is empty, under its title: %s", async (reason, message) => {
    const track = { ref: "local:t9", title: "Blue in Green", artist: "Band" } as const;
    const localMix = vi.fn(async () => ({
      mix: { ...shelf("similar", "similar:t9", { track }), track_count: 0, covers: [] },
      items: { items: [], total: 0 },
      reason,
    }));
    mount(LocalMix, { localMix }, { id: "similar:t9" });
    expect(await screen.findByText(message)).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Similar to Blue in Green" })).toBeTruthy();
    expect(screen.queryByText(/This mix is gone/)).toBeNull();
    expect(screen.queryByRole("button", { name: /^Play$/ })).toBeNull();
  });

  it("treats a mix with no tracks and no reason as gone", async () => {
    mount(LocalMix, { localMix: vi.fn(async () => ({ ...detail([]), mix: { ...detail([]).mix, track_count: 0 } })) }, {
      id: "genre:jazz",
    });
    expect(await screen.findByText(/This mix is gone/)).toBeTruthy();
  });

  it("shows the rows in the mix's order and plays them by ref, without the unavailable one", async () => {
    const localMix = vi.fn(async () => detail([track(1), track(2, { available: false }), track(3)]));
    const playTracks = vi.fn(async () => {});
    mount(LocalMix, { localMix, playTracks }, { id: "genre:jazz" });
    expect(await screen.findByText("Song 1")).toBeTruthy();
    expect(localMix).toHaveBeenCalledWith("genre:jazz", { offset: 0, limit: 200 });
    expect(screen.getByText("Jazz mix")).toBeTruthy();
    expect(screen.getByText(/Unavailable/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: /^Play$/ }));
    await waitFor(() => expect(playTracks).toHaveBeenCalledTimes(1));
    const [items, start, shuffle] = playTracks.mock.calls[0] as unknown as [{ track_id: string }[], number, boolean];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect([start, shuffle]).toEqual([0, false]);
  });

  it("reads every page", async () => {
    const localMix = vi.fn(async (_id: string, page: { offset: number }) =>
      page.offset === 0 ? detail([track(1), track(2)], 3) : detail([track(3)], 3),
    );
    mount(LocalMix, { localMix }, { id: "genre:jazz" });
    expect(await screen.findByText("Song 3")).toBeTruthy();
    expect(localMix).toHaveBeenCalledTimes(2);
  });

  it("says the mix is gone instead of showing an error", async () => {
    const localMix = vi.fn(async () => Promise.reject(new Error("that mix is not in the library any more")));
    mount(LocalMix, { localMix }, { id: "genre:jazz" });
    expect(await screen.findByText(/This mix is gone/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /retry/i })).toBeNull();
  });
});
