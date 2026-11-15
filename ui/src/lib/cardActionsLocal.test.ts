// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { TrackSummary } from "./api";
import { createCardActions } from "./cardActions";
import { t } from "./i18n.svelte";
import type { Toasts } from "./toasts.svelte";

const api = vi.hoisted(() => ({
  libraryAlbum: vi.fn(),
  playTracks: vi.fn(),
  queueAdd: vi.fn(),
  queuePlayNext: vi.fn(),
}));

vi.mock("./api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./api")>();
  return { ...actual, api: { ...actual.api, ...api } };
});

const track = (n: number, available = true): TrackSummary => ({
  track: `local:t${n}`,
  title: `Song ${n}`,
  artist: "Artist",
  duration_secs: 60,
  available,
});

const album = { album: "local:b1", title: "Album", artist: "Artist", compilation: false };

beforeEach(() => {
  vi.clearAllMocks();
});

describe("a library album's card", () => {
  it("plays its playable tracks through the library, leaving out one whose drive is not connected", async () => {
    api.libraryAlbum.mockResolvedValue({ album, tracks: [track(1), track(2, false), track(3)] });
    const toasts = { show: vi.fn(), toasts: [] } as unknown as Toasts;
    const actions = createCardActions({
      nav: { goto: vi.fn() } as never,
      toasts,
      favorites: {} as never,
      playlistActions: {} as never,
    });
    await actions.play({ kind: "album", id: "local:b1", title: "Album" });
    expect(api.libraryAlbum).toHaveBeenCalledWith("local:b1");
    const [items, start, shuffle] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start).toBe(0);
    expect(shuffle).toBe(false);
    expect(toasts.show).not.toHaveBeenCalled();
  });

  it("says so, and plays nothing, when none of its tracks can play", async () => {
    api.libraryAlbum.mockResolvedValue({ album, tracks: [track(1, false)] });
    const toasts = { show: vi.fn(), toasts: [] } as unknown as Toasts;
    const actions = createCardActions({
      nav: { goto: vi.fn() } as never,
      toasts,
      favorites: {} as never,
      playlistActions: {} as never,
    });
    await actions.play({ kind: "album", id: "local:b1", title: "Album" });
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(toasts.show).toHaveBeenCalledWith(t("local.playable.none"), { severity: "info" });
  });
});
