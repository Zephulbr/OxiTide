import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type Track } from "./api";
import {
  payloadCount,
  payloadCovers,
  payloadLabel,
  payloadSourcePlaylist,
  payloadSourceTable,
  resolveTracks,
  type DragPayload,
} from "./dragPayload";
import { trackRowFromTidal, type TrackRow } from "./rows";

vi.mock("./api", () => ({
  api: {
    getTrack: vi.fn(),
    getAlbumTracks: vi.fn(),
    getPlaylistTracks: vi.fn(),
    getMix: vi.fn(),
    getTrackSummaries: vi.fn(),
    oxitidePlaylist: vi.fn(),
  },
}));

const COVER = "a1b2c3d4-0000-4000-8000-000000000001";

/// A TIDAL track as the API returns it.
function dto(id: number, cover: string | null = null): Track {
  return {
    id,
    title: `T${id}`,
    duration: 1,
    artists: [],
    trackNumber: 1,
    volumeNumber: 1,
    explicit: false,
    album: cover === null ? undefined : { id: 1, title: "A", cover },
  } as Track;
}

/// The same track as a row, as a view hands it to the table.
function track(id: number, cover: string | null = null): TrackRow {
  return trackRowFromTidal(dto(id, cover));
}

beforeEach(() => vi.clearAllMocks());

describe("payloadLabel", () => {
  it("names one track, counts several", () => {
    expect(payloadLabel({ kind: "tracks", tracks: [track(1)] })).toBe("T1");
    expect(payloadLabel({ kind: "tracks", tracks: [track(1), track(2), track(3)] })).toBe("3 tracks");
    expect(payloadLabel({ kind: "track-id", id: "tidal:4", title: "Song" })).toBe("Song");
  });

  it("names a collection, falling back to its kind", () => {
    expect(payloadLabel({ kind: "collection", target: { kind: "album", id: "tidal:1", title: "LP" } })).toBe("LP");
    expect(payloadLabel({ kind: "collection", target: { kind: "album", id: "tidal:1" } })).toBe("Album");
    expect(payloadLabel({ kind: "collection", target: { kind: "playlist", id: "p" } })).toBe("Playlist");
    expect(payloadLabel({ kind: "collection", target: { kind: "mix", id: "m", title: "" } })).toBe("Mix");
  });
});

describe("payload helpers", () => {
  it("covers stack at most two", () => {
    const p: DragPayload = { kind: "tracks", tracks: [track(1, COVER), track(2), track(3, "b2c3d4e5-0000-4000-8000-000000000003")] };
    expect(payloadCovers(p)).toEqual([`tidal:${COVER}`, null]);
    expect(payloadCovers({ kind: "track-id", id: "tidal:1", title: "x", cover: "z" })).toEqual(["z"]);
  });

  it("counts known track totals only", () => {
    expect(payloadCount({ kind: "tracks", tracks: [track(1), track(2)] })).toBe(2);
    expect(payloadCount({ kind: "track-id", id: "tidal:1", title: "x" })).toBe(1);
    expect(payloadCount({ kind: "collection", target: { kind: "album", id: "tidal:1" } })).toBeNull();
  });

  it("knows the source playlist of rows and of a dragged playlist", () => {
    expect(
      payloadSourcePlaylist({ kind: "tracks", tracks: [], source: { tableId: "t", playlistId: "p1" } }),
    ).toBe("p1");
    expect(payloadSourcePlaylist({ kind: "collection", target: { kind: "playlist", id: "p2" } })).toBe("p2");
    expect(payloadSourcePlaylist({ kind: "collection", target: { kind: "album", id: "tidal:3" } })).toBeNull();
    expect(payloadSourcePlaylist({ kind: "track-id", id: "tidal:1", title: "x" })).toBeNull();
  });

  it("knows the source table of rows only", () => {
    expect(payloadSourceTable({ kind: "tracks", tracks: [], source: { tableId: "t1" } })).toBe("t1");
    expect(payloadSourceTable({ kind: "tracks", tracks: [] })).toBeNull();
    expect(payloadSourceTable({ kind: "track-id", id: "tidal:1", title: "x" })).toBeNull();
  });
});

describe("resolveTracks", () => {
  it("returns carried tracks without a request", async () => {
    const tracks = [track(1)];
    expect(await resolveTracks({ kind: "tracks", tracks })).toBe(tracks);
    expect(api.getTrack).not.toHaveBeenCalled();
  });

  it("fetches a lone track id and converts it", async () => {
    vi.mocked(api.getTrack).mockResolvedValue(dto(9));
    expect(await resolveTracks({ kind: "track-id", id: "tidal:9", title: "T9" })).toEqual([track(9)]);
    expect(api.getTrack).toHaveBeenCalledWith(9);
  });

  /// Another source's track resolves through that source's summary, not TIDAL's catalogue.
  it("resolves a lone ref from another source through its source", async () => {
    const summary: TrackRow = { track: "local:f3k9a", title: "Local", artist: "A", duration_secs: 1, available: true };
    vi.mocked(api.getTrackSummaries).mockResolvedValueOnce([summary]);
    expect(await resolveTracks({ kind: "track-id", id: "local:f3k9a", title: "Local" })).toEqual([summary]);
    expect(api.getTrack).not.toHaveBeenCalled();
    expect(api.getTrackSummaries).toHaveBeenCalledWith(["local:f3k9a"]);
  });

  it("refuses a lone ref its source no longer resolves", async () => {
    vi.mocked(api.getTrackSummaries).mockResolvedValueOnce([null]);
    await expect(resolveTracks({ kind: "track-id", id: "local:gone", title: "Gone" })).rejects.toThrow(
      "no longer available",
    );
  });

  it("reads an OxiTide playlist dragged from the sidebar from its own entries", async () => {
    const entry = {
      position: 0,
      track: "local:a",
      snapshot: { track_id: "local:a", title: "Kept", artist: "A", album: "", duration_secs: 1 },
      added_at: 0,
    };
    vi.mocked(api.oxitidePlaylist).mockResolvedValueOnce({
      playlist: {} as never,
      entries: { items: [entry as never], total: 1 },
    });
    const rows = await resolveTracks({ kind: "collection", target: { kind: "playlist", id: "oxitide:p" } });
    expect(rows.map((row) => row.title)).toEqual(["Kept"]);
    expect(api.getPlaylistTracks).not.toHaveBeenCalled();
  });

  it("loads each collection kind and converts it", async () => {
    vi.mocked(api.getAlbumTracks).mockResolvedValue([dto(1)]);
    vi.mocked(api.getPlaylistTracks).mockResolvedValue([dto(2)]);
    vi.mocked(api.getMix).mockResolvedValue({ id: "m", title: "M", tracks: [dto(3)] });
    expect(await resolveTracks({ kind: "collection", target: { kind: "album", id: "tidal:5" } })).toEqual([track(1)]);
    expect(api.getAlbumTracks).toHaveBeenCalledWith(5);
    expect(await resolveTracks({ kind: "collection", target: { kind: "playlist", id: "p" } })).toEqual([track(2)]);
    expect(api.getPlaylistTracks).toHaveBeenCalledWith("p");
    expect(await resolveTracks({ kind: "collection", target: { kind: "mix", id: "m" } })).toEqual([track(3)]);
    expect(api.getMix).toHaveBeenCalledWith("m");
  });
});
