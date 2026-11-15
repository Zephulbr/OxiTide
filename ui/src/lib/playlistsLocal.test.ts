import { describe, expect, it, vi } from "vitest";
import { payloadIsLibraryOnly, type DragPayload } from "./dragPayload";
import { t } from "./i18n.svelte";
import { playlistDropZone } from "./playlistDrop";
import { createPlaylistActions, type PlaylistActions } from "./playlists.svelte";
import type { TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";

vi.mock("./api", () => ({ api: {} }));

const library: TrackRow = { track: "local:t1", title: "Library", artist: "A", duration_secs: 1, available: true };
const tidal: TrackRow = { track: "tidal:7", title: "TIDAL", artist: "A", duration_secs: 1, available: true };
const owned = { uuid: "p1", title: "Mine", owned: true };

describe("drops onto a TIDAL playlist", () => {
  it("refuses a drop that holds only library tracks, and says why", () => {
    const zone = playlistDropZone(owned, {} as PlaylistActions, () => {});
    const payload: DragPayload = { kind: "tracks", tracks: [library] };
    expect(zone.accepts?.(payload)).toEqual({ ok: false, reason: t("picker.notTidalTrack") });
  });

  it("accepts a mixed drop; the library rows are left out when it is added", () => {
    const zone = playlistDropZone(owned, {} as PlaylistActions, () => {});
    const payload: DragPayload = { kind: "tracks", tracks: [library, tidal] };
    expect(zone.accepts?.(payload)).toMatchObject({ ok: true });
  });

  it("refuses a library album, and a library track dragged alone", () => {
    expect(payloadIsLibraryOnly({ kind: "collection", target: { kind: "album", id: "local:b1" } })).toBe(true);
    expect(payloadIsLibraryOnly({ kind: "track-id", id: "local:t1", title: "x" })).toBe(true);
    expect(payloadIsLibraryOnly({ kind: "track-id", id: "tidal:7", title: "x" })).toBe(false);
    expect(payloadIsLibraryOnly({ kind: "tracks", tracks: [] })).toBe(false);
    expect(payloadIsLibraryOnly({ kind: "tracks", tracks: [tidal] })).toBe(false);
  });
});

describe("the add-to-playlist picker", () => {
  it("does not open for library tracks alone, and says so", () => {
    const toasts = { show: vi.fn(), toasts: [] } as unknown as Toasts;
    const actions = createPlaylistActions(toasts);
    actions.openPicker([library]);
    expect(actions.open).toBe(false);
    expect(toasts.show).toHaveBeenCalledWith(t("picker.notTidalTrack"), { severity: "info" });
  });

  it("opens with the TIDAL rows, and says what it left out", () => {
    const toasts = { show: vi.fn(), toasts: [] } as unknown as Toasts;
    const actions = createPlaylistActions(toasts);
    actions.openPicker([library, tidal]);
    expect(actions.open).toBe(true);
    expect(actions.pendingTrackIds).toEqual([7]);
    expect(toasts.show).toHaveBeenCalledWith(t("picker.notTidalTrack"), { severity: "info" });
  });
});
