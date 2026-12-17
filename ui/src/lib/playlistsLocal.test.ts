import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { payloadIsLibraryOnly, type DragPayload } from "./dragPayload";
import { t } from "./i18n.svelte";
import type { OxitidePlaylists } from "./oxitidePlaylists.svelte";
import { oxitidePlaylistDropZone, playlistDropZone } from "./playlistDrop";
import { createPlaylistActions, type PlaylistActions } from "./playlists.svelte";
import type { TrackRow } from "./rows";
import type { Toasts } from "./toasts.svelte";

vi.mock("./api", () => ({
  api: {
    oxitidePlaylistAdd: vi.fn(),
    oxitidePlaylistCreate: vi.fn(),
    getTrackSummaries: vi.fn(),
  },
}));

const library: TrackRow = { track: "local:t1", title: "Library", artist: "A", duration_secs: 1, available: true };
const tidal: TrackRow = { track: "tidal:7", title: "TIDAL", artist: "A", duration_secs: 1, available: true };
const owned = { uuid: "p1", title: "Mine", owned: true };
const mine = { id: "oxitide:11111111-1111-4111-8111-111111111111" as const, name: "Road trip" };

function toasts(): Toasts {
  return { show: vi.fn(), toasts: [] } as unknown as Toasts;
}

/// A store double: records what the actions hand it.
function fakeStore() {
  return {
    list: [],
    loaded: true,
    error: "",
    change: { ref: null, seq: 0 },
    get: vi.fn(),
    start: vi.fn(),
    refresh: vi.fn(),
    apply: vi.fn(),
    drop: vi.fn(),
    create: vi.fn(async (name: string) => ({ ...mine, name, description: "", created_at: 1, updated_at: 1, count: 1, covers: [] })),
  } as unknown as OxitidePlaylists & { apply: ReturnType<typeof vi.fn>; create: ReturnType<typeof vi.fn> };
}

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

describe("drops onto an OxiTide playlist", () => {
  it("takes a library track, a TIDAL track and a whole album of either", () => {
    const zone = oxitidePlaylistDropZone(mine, {} as PlaylistActions, () => {});
    for (const payload of [
      { kind: "tracks", tracks: [library] },
      { kind: "tracks", tracks: [library, tidal] },
      { kind: "track-id", id: "local:t1", title: "x" },
      { kind: "collection", target: { kind: "album", id: "local:b1" } },
    ] as DragPayload[]) {
      expect(zone.accepts?.(payload)).toEqual({ ok: true, hint: t("playlist.drop.addTo", { playlist: "Road trip" }) });
    }
  });

  it("refuses rows dragged out of the playlist itself, and the playlist dragged onto itself", () => {
    const zone = oxitidePlaylistDropZone(mine, {} as PlaylistActions, () => {});
    const refusal = { ok: false, reason: t("playlist.drop.alreadyHere") };
    expect(zone.accepts?.({ kind: "tracks", tracks: [library], source: { playlistId: mine.id } })).toEqual(refusal);
    expect(zone.accepts?.({ kind: "collection", target: { kind: "playlist", id: mine.id } })).toEqual(refusal);
  });

  it("hands the dropped tracks to the actions, asking first when there are several", async () => {
    const addTracksToOxitide = vi.fn(async (_playlist: unknown, _tracks: unknown, _options?: unknown) => {});
    const zone = oxitidePlaylistDropZone(mine, { addTracksToOxitide } as unknown as PlaylistActions, () => {});
    await zone.drop?.({ kind: "tracks", tracks: [library, tidal] }, { x: 0, y: 0 });
    expect(addTracksToOxitide).toHaveBeenCalledWith(mine, expect.any(Function), {
      onOpen: expect.any(Function),
      confirm: true,
      from: undefined,
    });
    const resolve = addTracksToOxitide.mock.calls[0][1] as () => Promise<TrackRow[]>;
    expect(typeof resolve).toBe("function");
    expect(await resolve()).toEqual([library, tidal]);
  });
});

describe("the add-to-playlist picker", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("opens for library tracks alone: an OxiTide playlist takes them, TIDAL's list has nothing to take", () => {
    const actions = createPlaylistActions(toasts(), fakeStore());
    actions.openPicker([library]);
    expect(actions.open).toBe(true);
    expect(actions.pendingRows).toEqual([library]);
    expect(actions.pendingTrackIds).toEqual([]);
  });

  it("opens with every row, and keeps the TIDAL ids apart for TIDAL's playlists", () => {
    const actions = createPlaylistActions(toasts(), fakeStore());
    actions.openPicker([library, tidal]);
    expect(actions.open).toBe(true);
    expect(actions.pendingRows).toEqual([library, tidal]);
    expect(actions.pendingTrackIds).toEqual([7]);
  });

  it("adds every pending row to an OxiTide playlist as queue items, repeats included", async () => {
    const store = fakeStore();
    const shown = toasts();
    vi.mocked(api.oxitidePlaylistAdd).mockResolvedValue({ ...mine, description: "", created_at: 1, updated_at: 2, covers: [], count:3 });
    const actions = createPlaylistActions(shown, store);
    actions.openPicker([library, tidal, library]);
    await actions.addToOxitide(mine);

    const [id, items] = vi.mocked(api.oxitidePlaylistAdd).mock.calls[0];
    expect(id).toBe(mine.id);
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "tidal:7", "local:t1"]);
    expect(store.apply).toHaveBeenCalled();
    expect(shown.show).toHaveBeenCalledWith(
      t("playlist.addedMany", { count: 3, playlist: "Road trip" }),
      expect.objectContaining({ severity: "success" }),
    );
    expect(actions.open).toBe(false);
  });

  it("reports a failed add and closes", async () => {
    const shown = toasts();
    vi.mocked(api.oxitidePlaylistAdd).mockRejectedValue("library is busy");
    const actions = createPlaylistActions(shown, fakeStore());
    actions.openPicker([library]);
    await actions.addToOxitide(mine);
    expect(shown.show).toHaveBeenCalledWith(expect.stringContaining("library is busy"), { severity: "error" });
    expect(actions.open).toBe(false);
  });

  it("creates an OxiTide playlist from the pending rows", async () => {
    const store = fakeStore();
    const actions = createPlaylistActions(toasts(), store);
    actions.openPicker([library, tidal]);
    actions.openCreateOxitide(actions.pendingRows);
    expect(actions.step).toBe("create-oxitide");
    const made = await actions.createOxitide("Fresh", "");
    expect(made?.name).toBe("Fresh");
    const [name, description, items] = store.create.mock.calls[0];
    expect([name, description]).toEqual(["Fresh", ""]);
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "tidal:7"]);
    expect(actions.open).toBe(false);
  });

  it("opens the create step for the saved queue with its own heading", () => {
    const actions = createPlaylistActions(toasts(), fakeStore());
    actions.openCreateOxitide([library], { saveQueue: true });
    expect(actions.step).toBe("create-oxitide");
    expect(actions.savingQueue).toBe(true);
    actions.close();
    expect(actions.savingQueue).toBe(false);
  });

  it("opens the create step with a suggested name and the rows as snapshots (a mix saved as a playlist)", async () => {
    const store = fakeStore();
    const actions = createPlaylistActions(toasts(), store);
    actions.openCreateOxitide([library, tidal], { name: "Jazz mix" });
    expect(actions.step).toBe("create-oxitide");
    expect(actions.initialName).toBe("Jazz mix");
    expect(actions.savingQueue).toBe(false);
    await actions.createOxitide("Jazz mix", "");
    const [name, , items] = store.create.mock.calls[0];
    expect(name).toBe("Jazz mix");
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["local:t1", "tidal:7"]);
    // Closing forgets the suggestion, so the next create starts empty.
    expect(actions.initialName).toBe("");
  });

  it("asks before a drop of several tracks, then adds them to the OxiTide playlist", async () => {
    const store = fakeStore();
    vi.mocked(api.oxitidePlaylistAdd).mockResolvedValue({ ...mine, description: "", created_at: 1, updated_at: 2, covers: [], count:2 });
    const actions = createPlaylistActions(toasts(), store);
    await actions.addTracksToOxitide(mine, [library, tidal], { confirm: true, from: "An album" });
    expect(actions.step).toBe("confirm");
    expect(actions.confirming).toEqual({ playlist: { uuid: mine.id, title: "Road trip" }, count: 2, from: "An album" });
    expect(api.oxitidePlaylistAdd).not.toHaveBeenCalled();

    await actions.confirmAdd();
    expect(api.oxitidePlaylistAdd).toHaveBeenCalledTimes(1);
    expect(actions.open).toBe(false);
  });

  it("adds a single dropped track at once", async () => {
    vi.mocked(api.oxitidePlaylistAdd).mockResolvedValue({ ...mine, description: "", created_at: 1, updated_at: 2, covers: [], count:1 });
    const actions = createPlaylistActions(toasts(), fakeStore());
    await actions.addTracksToOxitide(mine, async () => [library], { confirm: true });
    expect(api.oxitidePlaylistAdd).toHaveBeenCalledTimes(1);
    expect(actions.open).toBe(false);
  });
});
