import { describe, expect, it, vi } from "vitest";
import type { Nav } from "./nav.svelte";
import { canJoinPlaylist, trackRowActions } from "./rowActions";
import type { TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";
import { trackInfo } from "./trackInfo.svelte";

const tidalRow: TrackRow = {
  track: "tidal:7",
  title: "Song",
  artist: "Ann",
  artists: [{ ref: "tidal:1", name: "Ann" }],
  duration_secs: 200,
  available: true,
};

const localRow: TrackRow = {
  track: "local:f3k9a",
  title: "Local song",
  artist: "Local artist",
  artists: [{ ref: "local:artist-1", name: "Local artist" }],
  duration_secs: 180,
  available: true,
};

const toasts = { show: vi.fn() } as unknown as Toasts;

describe("trackRowActions", () => {
  it("offers TIDAL's radio, Save for Later, track info and the picker for a TIDAL row", () => {
    const nav = { goto: vi.fn() } as unknown as Nav;
    const actions = trackRowActions(tidalRow, nav, toasts);
    expect(actions.canAddToPlaylist).toBe(true);
    expect(actions.later?.active).toBe(false);

    actions.startRadio?.();
    expect(nav.goto).toHaveBeenCalledWith({ name: "radio", id: "tidal:7" });

    actions.trackInfo?.();
    expect(trackInfo.request).toEqual({ id: 7, title: "Song" });
    trackInfo.close();
  });

  it("offers none of them for another source's row", () => {
    const nav = { goto: vi.fn() } as unknown as Nav;
    expect(trackRowActions(localRow, nav, toasts)).toEqual({ canAddToPlaylist: false });
    expect(nav.goto).not.toHaveBeenCalled();
  });
});

describe("canJoinPlaylist", () => {
  it("lets a TIDAL row join a playlist and a local row not", () => {
    expect(canJoinPlaylist(tidalRow)).toBe(true);
    expect(canJoinPlaylist(localRow)).toBe(false);
  });
});
