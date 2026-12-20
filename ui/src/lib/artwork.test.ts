import { describe, expect, it } from "vitest";
import {
  ARTIST_PICTURE_SIZE,
  artistArt,
  artistPictureSize,
  collageCovers,
  coverUrl,
  type CoverSize,
} from "./artwork";

/// The sizes both artist-picture CDN families serve (see artwork.ts).
const SHARED_PICTURE_SIZES: CoverSize[] = [160, 320, 750];

describe("artistArt", () => {
  it("prefers the picture at the artist size", () => {
    expect(artistArt({ picture: "p", cover_fallback: "c" })).toEqual({
      uuid: "p",
      size: ARTIST_PICTURE_SIZE,
    });
  });

  it("falls back to the album cover at an album size", () => {
    expect(artistArt({ picture: null, cover_fallback: "c" })).toEqual({ uuid: "c", size: 640 });
    expect(artistArt({})).toEqual({ uuid: null, size: 640 });
  });
});

describe("coverUrl", () => {
  it("maps a dashed uuid onto the image CDN path", () => {
    expect(coverUrl("abc-def-123", 320)).toBe(
      "https://resources.tidal.com/images/abc/def/123/320x320.jpg",
    );
  });

  it("supports every sanctioned size", () => {
    for (const size of [80, 160, 320, 480, 640, 750, 1280] as const) {
      expect(coverUrl("u", size)).toContain(`/${size}x${size}.jpg`);
    }
  });

  /// Older artist pictures 403 at 640 and newer ones at 480 (the Overrated
  /// picture, 2026-12-19); only 160/320/750 exist in both families.
  it("uses a size both artist-picture families serve", () => {
    expect(ARTIST_PICTURE_SIZE).toBe(750);
    expect(coverUrl("u", ARTIST_PICTURE_SIZE)).toContain("/750x750.jpg");
  });

  /// Review Focus: an empty uuid must not produce a broken-image request.
  it("returns empty for an empty uuid", () => {
    expect(coverUrl("", 320)).toBe("");
  });

  /// Mix rows from pages endpoints carry a ready-made CDN url instead of a
  /// dashed uuid; it must not be mangled into `.../https://...`.
  it("leaves an absolute CDN url untouched", () => {
    const url = "https://resources.tidal.com/images/a/b/640x640.jpg";
    expect(coverUrl(url, 320)).toBe(url);
  });
});

describe("artistPictureSize", () => {
  it("rounds a drawn size up to one both families serve", () => {
    expect(artistPictureSize(80)).toBe(160);
    expect(artistPictureSize(160)).toBe(160);
    expect(artistPictureSize(320)).toBe(320);
    expect(artistPictureSize(480)).toBe(750);
    expect(artistPictureSize(640)).toBe(750);
    expect(artistPictureSize(1280)).toBe(750);
  });

  it("never asks for 480 or 640", () => {
    for (const shown of [80, 160, 320, 480, 640, 750, 1280] as const) {
      expect(SHARED_PICTURE_SIZES).toContain(artistPictureSize(shown));
    }
  });
});

describe("collageCovers", () => {
  it("keeps first-seen order and drops duplicate albums", () => {
    expect(collageCovers(["a", "a", "b", "a", "c", "d", "e"])).toEqual(["a", "b", "c", "d"]);
  });

  it("skips null and empty covers", () => {
    expect(collageCovers([null, "", undefined, "a", "b", "c", "d"])).toEqual(["a", "b", "c", "d"]);
  });

  it("returns empty when no track has a cover", () => {
    expect(collageCovers([null, "", undefined])).toEqual([]);
    expect(collageCovers([])).toEqual([]);
  });

  it("leaves a single distinct album as one tile", () => {
    expect(collageCovers(["a", "a", "a"])).toEqual(["a"]);
  });

  it("repeat-fills four tiles from two distinct albums", () => {
    expect(collageCovers(["a", "b"])).toEqual(["a", "b", "a", "b"]);
  });

  it("repeat-fills four tiles from three distinct albums", () => {
    expect(collageCovers(["a", "b", "c"])).toEqual(["a", "b", "c", "a"]);
  });

  it("respects a smaller tile count", () => {
    expect(collageCovers(["a", "b", "c", "d", "e"], 2)).toEqual(["a", "b"]);
  });
});
