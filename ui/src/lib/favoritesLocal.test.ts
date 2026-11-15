import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SourceInfo } from "./api";
import { api } from "./api";
import { createFavorites } from "./favorites.svelte";
import { t } from "./i18n.svelte";
import type { SourceChange, Sources } from "./sources.svelte";
import type { Toasts } from "./toasts.svelte";

vi.mock("./api", () => ({
  api: {
    getFavoriteIds: vi.fn(),
    setFavoriteTrack: vi.fn(),
    setFavoriteAlbum: vi.fn(),
    setFavoriteArtist: vi.fn(),
    setFavorite: vi.fn(),
    getFavoriteRefs: vi.fn(),
  },
}));

const toastsShown: string[] = [];
const toasts = {
  show: (message: string) => {
    toastsShown.push(message);
    return 0;
  },
  toasts: [],
} as unknown as Toasts;

/// A source list stand-in: the test emits the changes the app's store would.
function fakeSources() {
  const listeners = new Set<(change: SourceChange) => void>();
  const sources = {
    onChange(listener: (change: SourceChange) => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  } as unknown as Sources;
  return {
    sources,
    emit(info: SourceInfo, previousState?: SourceInfo["state"], previousActivity?: SourceInfo["activity"]) {
      for (const listener of listeners) listener({ info, previousState, previousActivity });
    },
  };
}

function local(overrides: Partial<SourceInfo> = {}): SourceInfo {
  return {
    key: "local",
    kind: "local",
    name: "Local",
    state: "ready",
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
    ...overrides,
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  vi.clearAllMocks();
  toastsShown.length = 0;
  vi.mocked(api.setFavorite).mockResolvedValue(undefined);
  vi.mocked(api.getFavoriteRefs).mockResolvedValue({ tracks: [], albums: [], artists: [] });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("favorites of a source other than TIDAL", () => {
  it("writes a local track through set_favorite, not TIDAL's numeric command", async () => {
    const favorites = createFavorites(toasts, fakeSources().sources);
    expect(await favorites.toggleTrack("local:t1")).toBe(true);
    expect(api.setFavorite).toHaveBeenCalledWith({ kind: "track", ref: "local:t1" }, true);
    expect(api.setFavoriteTrack).not.toHaveBeenCalled();
    expect(favorites.hasTrack("local:t1")).toBe(true);
  });

  it("writes a local album and artist through set_favorite", async () => {
    const favorites = createFavorites(toasts, fakeSources().sources);
    await favorites.toggleAlbum("local:b1");
    await favorites.toggleArtist("local:r1");
    expect(api.setFavorite).toHaveBeenCalledWith({ kind: "album", ref: "local:b1" }, true);
    expect(api.setFavorite).toHaveBeenCalledWith({ kind: "artist", ref: "local:r1" }, true);
    expect(favorites.hasAlbum("local:b1")).toBe(true);
    expect(favorites.hasArtist("local:r1")).toBe(true);
  });

  it("reverts a failed local write and says why when the library is still opening", async () => {
    vi.mocked(api.setFavorite).mockRejectedValueOnce("the library is still opening");
    const favorites = createFavorites(toasts, fakeSources().sources);
    expect(await favorites.toggleTrack("local:t1")).toBeNull();
    expect(favorites.hasTrack("local:t1")).toBe(false);
    expect(toastsShown).toEqual([t("local.error.opening")]);
  });

  it("keeps a local unfavorite out of TIDAL's removals, which are numeric", async () => {
    const favorites = createFavorites(toasts, fakeSources().sources);
    await favorites.toggleTrack("local:t1");
    await favorites.toggleTrack("local:t1");
    expect(favorites.pendingRemovalsToDrop(new Set([1]))).toEqual([]);
    expect(api.setFavorite).toHaveBeenLastCalledWith({ kind: "track", ref: "local:t1" }, false);
  });

  it("re-reads a source when it settles, replacing the refs a re-find changed", async () => {
    const fake = fakeSources();
    const favorites = createFavorites(toasts, fake.sources);
    vi.mocked(api.getFavoriteRefs).mockResolvedValueOnce({ tracks: ["local:t1"], albums: [], artists: [] });
    fake.emit(local(), undefined, undefined);
    await flush();
    expect(api.getFavoriteRefs).toHaveBeenCalledWith("local");
    expect(favorites.hasTrack("local:t1")).toBe(true);

    vi.mocked(api.getFavoriteRefs).mockResolvedValueOnce({ tracks: ["local:t2"], albums: [], artists: [] });
    fake.emit(local(), "ready", { kind: "scanning", done: 4, total: 4 });
    await flush();
    expect(favorites.hasTrack("local:t1")).toBe(false);
    expect(favorites.hasTrack("local:t2")).toBe(true);
  });

  it("does not re-read on an idle report that changes nothing", async () => {
    const fake = fakeSources();
    createFavorites(toasts, fake.sources);
    fake.emit(local(), "ready", { kind: "none" });
    await flush();
    expect(api.getFavoriteRefs).not.toHaveBeenCalled();
  });

  it("does not read a source that is disabled, not set up, or TIDAL", async () => {
    const fake = fakeSources();
    createFavorites(toasts, fake.sources);
    fake.emit(local({ state: "disabled" }));
    fake.emit(local({ state: "needs_setup" }));
    fake.emit({ ...local(), key: "tidal", kind: "tidal", name: "TIDAL" });
    await flush();
    expect(api.getFavoriteRefs).not.toHaveBeenCalled();
  });

  it("keeps a toggle made while a re-read was in flight", async () => {
    const fake = fakeSources();
    const favorites = createFavorites(toasts, fake.sources);
    let answer: (value: { tracks: string[]; albums: string[]; artists: string[] }) => void = () => {};
    vi.mocked(api.getFavoriteRefs).mockImplementationOnce(
      () => new Promise((resolve) => (answer = resolve)) as never,
    );
    fake.emit(local());
    await flush();
    expect(await favorites.toggleTrack("local:t3")).toBe(true);
    answer({ tracks: [], albums: [], artists: [] });
    await flush();
    expect(favorites.hasTrack("local:t3")).toBe(true);
  });

  it("retries a source that is still opening, then stops quietly", async () => {
    vi.useFakeTimers();
    const fake = fakeSources();
    createFavorites(toasts, fake.sources);
    vi.mocked(api.getFavoriteRefs).mockRejectedValue("the library is still opening");
    fake.emit(local());
    await vi.advanceTimersByTimeAsync(0);
    expect(api.getFavoriteRefs).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1000);
    expect(api.getFavoriteRefs).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(3000);
    await vi.advanceTimersByTimeAsync(9000);
    expect(api.getFavoriteRefs).toHaveBeenCalledTimes(4);
    await vi.advanceTimersByTimeAsync(60000);
    expect(api.getFavoriteRefs).toHaveBeenCalledTimes(4);
    expect(toastsShown).toEqual([]);
  });

  it("reset clears TIDAL's favorites and keeps the local ones", async () => {
    const favorites = createFavorites(toasts, fakeSources().sources);
    vi.mocked(api.getFavoriteIds).mockResolvedValueOnce({ tracks: [1], albums: [], artists: [] });
    await favorites.hydrate();
    await favorites.toggleTrack("local:t1");
    expect(favorites.hasTrack("tidal:1")).toBe(true);

    favorites.reset();
    expect(favorites.hasTrack("tidal:1")).toBe(false);
    expect(favorites.hasTrack("local:t1")).toBe(true);
    expect(favorites.hydrated).toBe(false);
  });
});
