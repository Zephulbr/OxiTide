import { describe, expect, it } from "vitest";
import type { ArtistLink } from "./api";
import { hereTargets, menuArtists } from "./nameLinks";

describe("hereTargets", () => {
  it("reads the album and artist pages, including the artist's full lists", () => {
    expect(hereTargets({ name: "album", id: "tidal:7" })).toEqual({
      albumRef: "tidal:7",
      artistRef: null,
    });
    expect(hereTargets({ name: "artist", id: "tidal:3" })).toEqual({
      albumRef: null,
      artistRef: "tidal:3",
    });
    expect(hereTargets({ name: "artist-all", id: "tidal:3", tab: "tracks" })).toEqual({
      albumRef: null,
      artistRef: "tidal:3",
    });
    expect(hereTargets({ name: "playlist", id: "p" })).toEqual({ albumRef: null, artistRef: null });
  });
});

describe("menuArtists", () => {
  const a = (id: number): ArtistLink => ({ ref: `tidal:${id}`, name: `A${id}` });

  it("drops the current artist and duplicates, keeping at most three", () => {
    const here = { albumRef: null, artistRef: "tidal:2" as const };
    expect(menuArtists([a(1), a(2), a(1), a(3), a(4), a(5)], here).map((x) => x.ref)).toEqual([
      "tidal:1",
      "tidal:3",
      "tidal:4",
    ]);
  });

  it("keeps everyone off an artist page", () => {
    expect(menuArtists([a(1), a(2)], null).map((x) => x.ref)).toEqual(["tidal:1", "tidal:2"]);
  });
});
