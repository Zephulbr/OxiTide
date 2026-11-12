import { describe, expect, it } from "vitest";
import {
  historyToQueueItem,
  trackToQueueItem,
  type HistoryEntry,
  type Track,
} from "./api";
import { tidalArtistLinks } from "./refs";

const UUID = "0f8fad5b-d9cb-469f-a165-70867728950e";
const IMAGE_URL = "https://images.tidal.com/x/y.jpg";

function track(patch: Partial<Track> = {}): Track {
  return {
    id: 77646170,
    title: "T",
    duration: 200,
    artists: [{ id: 56, name: "A" }],
    album: { id: 12, title: "LP", cover: UUID },
    trackNumber: 1,
    volumeNumber: 1,
    explicit: false,
    ...patch,
  };
}

describe("trackToQueueItem", () => {
  it("builds the contract's refs from TIDAL's numeric ids", () => {
    expect(trackToQueueItem(track())).toEqual({
      track_id: "tidal:77646170",
      title: "T",
      artist: "A",
      album: "LP",
      duration_secs: 200,
      cover: `tidal:${UUID}`,
      artist_refs: [{ ref: "tidal:56", name: "A" }],
      album_id: "tidal:12",
    });
  });

  it("keeps an absolute cover url as a url art ref", () => {
    const item = trackToQueueItem(track({ album: { id: 12, title: "LP", cover: IMAGE_URL } }));
    expect(item.cover).toBe(`url:${IMAGE_URL}`);
  });

  it("has no album or cover when the track has none", () => {
    const item = trackToQueueItem(track({ album: null }));
    expect(item.album).toBe("");
    expect(item.cover).toBeNull();
    expect(item.album_id).toBeNull();
  });
});

describe("historyToQueueItem", () => {
  it("passes a history record's refs through unchanged", () => {
    const entry: HistoryEntry = {
      track_id: "local:f3k9a",
      title: "Local",
      artist: "Me",
      album: "Files",
      duration_secs: 90,
      cover: "local:a1b2",
      started_at: 10,
      listened_ms: 1000,
      completed: true,
      artist_refs: [{ ref: "local:r7", name: "Me" }],
      album_id: "local:b3",
    };
    expect(historyToQueueItem(entry)).toEqual({
      track_id: "local:f3k9a",
      title: "Local",
      artist: "Me",
      album: "Files",
      duration_secs: 90,
      cover: "local:a1b2",
      artist_refs: [{ ref: "local:r7", name: "Me" }],
      album_id: "local:b3",
    });
  });

  it("reads a 1.x record's missing name links as none", () => {
    const entry: HistoryEntry = {
      track_id: "tidal:7",
      title: "T",
      artist: "A",
      album: "",
      duration_secs: 1,
      started_at: 0,
      listened_ms: 0,
      completed: false,
    };
    const item = historyToQueueItem(entry);
    expect(item.cover).toBeNull();
    expect(item.artist_refs).toBeUndefined();
    expect(item.album_id).toBeNull();
  });
});

describe("tidalArtistLinks", () => {
  it("maps TIDAL artists to core's ArtistLink refs", () => {
    expect(tidalArtistLinks([{ id: 1, name: "A" }, { id: 2, name: "B" }])).toEqual([
      { ref: "tidal:1", name: "A" },
      { ref: "tidal:2", name: "B" },
    ]);
  });
});
