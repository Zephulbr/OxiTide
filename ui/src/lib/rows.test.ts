import { describe, expect, it } from "vitest";
import { trackToQueueItem, type Track } from "./api";
import { rowToQueueItem, trackRowFromTidal, trackRows, type TrackRow } from "./rows";

const COVER = "a1b2c3d4-0000-4000-8000-000000000001";

function tidalTrack(overrides: Partial<Track> = {}): Track {
  return {
    id: 7,
    title: "Song",
    duration: 201,
    artists: [
      { id: 1, name: "Ann" },
      { id: 2, name: "Ben" },
    ],
    album: { id: 30, title: "Record", cover: COVER },
    audioQuality: "HI_RES_LOSSLESS",
    trackNumber: 4,
    volumeNumber: 2,
    explicit: true,
    mediaMetadata: { tags: [] },
    dateAdded: "2025-08-06T17:50:35.372+0000",
    popularity: 71,
    ...overrides,
  };
}

describe("trackRowFromTidal", () => {
  it("states a TIDAL track in refs and neutral names", () => {
    const row = trackRowFromTidal(tidalTrack());
    expect(row).toMatchObject({
      track: "tidal:7",
      title: "Song",
      artist: "Ann, Ben",
      artists: [
        { ref: "tidal:1", name: "Ann" },
        { ref: "tidal:2", name: "Ben" },
      ],
      album: "Record",
      album_ref: "tidal:30",
      duration_secs: 201,
      art: `tidal:${COVER}`,
      track_number: 4,
      disc_number: 2,
      explicit: true,
      available: true,
    });
  });

  it("carries TIDAL's extras: tier, rank, date added, popularity and album order", () => {
    const row = trackRowFromTidal(tidalTrack());
    expect(row.quality).toBe("max");
    expect(row.quality_rank).toBe(3);
    expect(row.added).toBe("2025-08-06T17:50:35.372+0000");
    expect(row.popularity).toBe(71);
    expect(row.album_order).toBe(30);
    expect(row.released).toBeUndefined();
  });

  it("takes the album's release date when the DTO embeds it", () => {
    const row = trackRowFromTidal(tidalTrack({ album: { id: 30, title: "Record", cover: COVER, releaseDate: "2019-02-01" } }));
    expect(row.released).toBe("2019-02-01");
  });

  it("reads the tier from audioQuality without the HiRes tag", () => {
    const untagged = { mediaMetadata: { tags: ["LOSSLESS"] } };
    expect(trackRowFromTidal(tidalTrack({ audioQuality: "LOSSLESS", ...untagged })).quality).toBe("lossless");
    expect(trackRowFromTidal(tidalTrack({ audioQuality: "HIGH", ...untagged })).quality).toBe("high");
    expect(trackRowFromTidal(tidalTrack({ audioQuality: "HI_RES_LOSSLESS", ...untagged })).quality).toBe("max");
  });

  it("takes the HiRes tag over a LOSSLESS audioQuality (TIDAL sends both for hi-res)", () => {
    const hiRes = { audioQuality: "LOSSLESS", mediaMetadata: { tags: ["LOSSLESS", "HIRES_LOSSLESS"] } };
    expect(trackRowFromTidal(tidalTrack(hiRes)).quality).toBe("max");
  });

  it("has no tier for an unknown or missing quality", () => {
    const untagged = { mediaMetadata: { tags: [] } };
    expect(trackRowFromTidal(tidalTrack({ audioQuality: null, ...untagged })).quality).toBeUndefined();
    expect(trackRowFromTidal(tidalTrack({ audioQuality: "SURROUND", ...untagged })).quality).toBeUndefined();
  });

  it("ranks a HiRes-tagged track above its tier name, and an untiered track not at all", () => {
    expect(trackRowFromTidal(tidalTrack({ audioQuality: "LOSSLESS" })).quality_rank).toBe(2);
    expect(
      trackRowFromTidal(
        tidalTrack({ audioQuality: "LOSSLESS", mediaMetadata: { tags: ["HIRES_LOSSLESS"] } }),
      ).quality_rank,
    ).toBe(3);
    expect(trackRowFromTidal(tidalTrack({ audioQuality: null })).quality_rank).toBeUndefined();
  });

  it("leaves the album fields out for a track without an album", () => {
    const row = trackRowFromTidal(tidalTrack({ album: null }));
    expect(row.album).toBeUndefined();
    expect(row.album_ref).toBeUndefined();
    expect(row.art).toBeUndefined();
    expect(row.album_order).toBeUndefined();
    expect(row.released).toBeUndefined();
  });
});

describe("trackRows", () => {
  it("converts each DTO once: the same DTO keeps its row object across lists", () => {
    const first = tidalTrack({ id: 1 });
    const second = tidalTrack({ id: 2 });
    const rows = trackRows([first, second]);
    const again = trackRows([first, second, tidalTrack({ id: 3 })]);
    expect(again[0]).toBe(rows[0]);
    expect(again[1]).toBe(rows[1]);
    expect(again[2].track).toBe("tidal:3");
  });

  it("returns the rows in the list's order", () => {
    expect(trackRows([tidalTrack({ id: 5 }), tidalTrack({ id: 6 })]).map((row) => row.track)).toEqual([
      "tidal:5",
      "tidal:6",
    ]);
  });
});

describe("rowToQueueItem", () => {
  it("builds the same queue item as trackToQueueItem for a TIDAL track", () => {
    const dto = tidalTrack();
    expect(rowToQueueItem(trackRowFromTidal(dto))).toEqual(trackToQueueItem(dto));
  });

  it("builds the same queue item for a TIDAL track without an album", () => {
    const dto = tidalTrack({ album: null, artists: [] });
    expect(rowToQueueItem(trackRowFromTidal(dto))).toEqual(trackToQueueItem(dto));
  });

  it("queues a local row by its ref, with no TIDAL fields", () => {
    const row: TrackRow = {
      track: "local:f3k9a",
      title: "Local song",
      artist: "Local artist",
      artists: [{ ref: "local:artist-1", name: "Local artist" }],
      album: "Local album",
      album_ref: "local:album-1",
      duration_secs: 180,
      available: true,
    };
    expect(rowToQueueItem(row)).toEqual({
      track_id: "local:f3k9a",
      title: "Local song",
      artist: "Local artist",
      album: "Local album",
      duration_secs: 180,
      cover: null,
      artist_refs: [{ ref: "local:artist-1", name: "Local artist" }],
      album_id: "local:album-1",
    });
  });
});
