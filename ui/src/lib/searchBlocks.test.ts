import { describe, expect, it } from "vitest";
import type { Album, AlbumSummary, ArtistSummary, SearchHits, SearchResults, Track, TrackSummary } from "./api";
import { blockIsEmpty, sourceBlock, sourceKinds, tidalBlock, TOP_SHOW } from "./searchBlocks";

const track = (id: number): Track => ({
  id,
  title: `Song ${id}`,
  duration: 200,
  artists: [{ id: 1, name: "AC/DC" }],
  trackNumber: 1,
  volumeNumber: 1,
  explicit: false,
});

const album: Album = {
  id: 50,
  title: "Back In Black",
  artists: [{ id: 1, name: "AC/DC" }],
  numberOfTracks: 10,
  duration: 1,
};

function tidalResults(tracks: number): SearchResults {
  return {
    tracks: { items: Array.from({ length: tracks }, (_, i) => track(i + 1)), totalNumberOfItems: 300 },
    albums: { items: [album] },
    artists: { items: [{ id: 1, name: "AC/DC" }] },
    playlists: { items: [] },
  };
}

function localHits(tracks: number): SearchHits {
  const rows: TrackSummary[] = Array.from({ length: tracks }, (_, i) => ({
    track: `local:tr${i}`,
    title: `Song ${i}`,
    artist: "AC/DC",
    duration_secs: 200,
    available: true,
  }));
  const albums: AlbumSummary[] = [{ album: "local:al1", title: "Back In Black", artist: "AC/DC", compilation: false }];
  const artists: ArtistSummary[] = [{ artist: "local:ar1", name: "AC/DC" }];
  return { tracks: rows, albums, artists };
}

describe("tidalBlock", () => {
  it("keeps the whole answer, converted as the TIDAL tab converts it", () => {
    const block = tidalBlock(tidalResults(12));
    expect(block.tracks).toHaveLength(12);
    expect(block.tracks[0].track).toBe("tidal:1");
    expect(block.albums[0].route).toEqual({ name: "album", id: "tidal:50" });
    expect(block.artists[0].title).toBe("AC/DC");
  });
});

describe("TOP_SHOW", () => {
  it("is the best few of each type a Top block shows", () => {
    expect(TOP_SHOW).toEqual({ tracks: 5, albums: 6, artists: 6 });
  });
});

describe("sourceBlock", () => {
  it("passes track summaries through as rows and makes cards of albums and artists", () => {
    const hits = localHits(3);
    const block = sourceBlock(hits);
    expect(block.tracks[0]).toBe(hits.tracks[0]);
    expect(block.albums[0].route).toEqual({ name: "album", id: "local:al1" });
    expect(block.artists[0].route).toEqual({ name: "artist", id: "local:ar1" });
    expect(block.artists[0].title).toBe("AC/DC");
  });

  it("keeps the whole answer, so a track played from a block queues all of it", () => {
    const hits = localHits(9);
    expect(sourceBlock(hits).tracks).toHaveLength(9);
    expect(hits.tracks).toHaveLength(9);
  });
});

describe("sourceKinds", () => {
  it("names the types that have rows, in chip order", () => {
    const hits = localHits(2);
    expect(sourceKinds(hits)).toEqual(["tracks", "albums", "artists"]);
    expect(sourceKinds({ ...hits, albums: [] })).toEqual(["tracks", "artists"]);
    expect(sourceKinds({ tracks: [], albums: [], artists: [] })).toEqual([]);
  });
});

describe("blockIsEmpty", () => {
  it("is true only when no type has rows", () => {
    expect(blockIsEmpty(sourceBlock({ tracks: [], albums: [], artists: [] }))).toBe(true);
    expect(blockIsEmpty(sourceBlock(localHits(1)))).toBe(false);
  });
});
