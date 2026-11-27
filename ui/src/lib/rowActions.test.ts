import { describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { t } from "./i18n.svelte";
import type { Nav } from "./nav.svelte";
import { trackRowActions } from "./rowActions";
import type { TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";
import { tagEditor } from "./tagEditor.svelte";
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
    expect(trackInfo.request).toEqual({ kind: "tidal", id: 7, title: "Song" });
    trackInfo.close();
  });

  it("offers no TIDAL action for a local row, but its Info panel and Show in folder", () => {
    const nav = { goto: vi.fn() } as unknown as Nav;
    const actions = trackRowActions(localRow, nav, toasts);
    expect(actions.startRadio).toBeUndefined();
    expect(actions.later).toBeUndefined();
    // Any track can join an OxiTide playlist (V2-D21).
    expect(actions.canAddToPlaylist).toBe(true);
    expect(nav.goto).not.toHaveBeenCalled();

    actions.trackInfo?.();
    expect(trackInfo.request).toEqual({ kind: "local", track: "local:f3k9a", title: "Local song" });
    trackInfo.close();
    expect(actions.showInFolder?.unavailable).toBeNull();
  });

  it("offers Similar vibe for a local row only, opening the mix seeded by it", () => {
    const nav = { goto: vi.fn() } as unknown as Nav;
    trackRowActions(localRow, nav, toasts).similarVibe?.();
    expect(nav.goto).toHaveBeenCalledWith({ name: "local-mix", id: "similar:f3k9a" });
    // An unavailable row offers it too: the mix is made from the stored analysis.
    expect(trackRowActions({ ...localRow, available: false }, nav, toasts).similarVibe).toBeDefined();
    expect(trackRowActions(tidalRow, nav, toasts).similarVibe).toBeUndefined();
    expect(trackRowActions({ ...localRow, track: "jellyfin:abc" }, nav, toasts).similarVibe).toBeUndefined();
    // A table without navigation has nowhere to open the mix.
    expect(trackRowActions(localRow, undefined, toasts).similarVibe).toBeUndefined();
  });

  it("offers Edit tags for a local row only, and it opens the editor on that row", () => {
    const open = vi.spyOn(tagEditor, "open").mockResolvedValue();
    trackRowActions(localRow, undefined, toasts).editTags?.();
    expect(open).toHaveBeenCalledWith(["local:f3k9a"]);
    open.mockRestore();
    expect(trackRowActions(tidalRow, undefined, toasts).editTags).toBeUndefined();
    expect(trackRowActions({ ...localRow, track: "jellyfin:abc" }, undefined, toasts).editTags).toBeUndefined();
  });

  it("disables Show in folder, with its reason, while the row's copies are away", () => {
    const away = trackRowActions({ ...localRow, available: false }, undefined, toasts);
    expect(away.showInFolder?.unavailable).toBe(t("localInfo.driveAway"));
  });

  it("toasts a refusal from Show in folder, translated where it is known", async () => {
    const refusal = vi
      .spyOn(api, "localShowInFolder")
      .mockRejectedValueOnce("the drive that holds this file is not connected");
    trackRowActions(localRow, undefined, toasts).showInFolder?.run();
    await vi.waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(t("localInfo.driveAway"), { severity: "error" }),
    );
    expect(refusal).toHaveBeenCalledWith("local:f3k9a");
    refusal.mockRestore();
  });

  it("offers only the playlist picker for a row of a source with no Info panel", () => {
    const remote: TrackRow = { ...localRow, track: "jellyfin:abc" };
    expect(trackRowActions(remote, undefined, toasts)).toEqual({ canAddToPlaylist: true });
  });
});
