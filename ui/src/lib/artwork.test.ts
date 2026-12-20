import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  ARTIST_PICTURE_SIZE,
  artistArt,
  artistPictureSize,
  collageCovers,
  coverUrl,
  type CoverSize,
} from "./artwork";

import localArt from "../../../crates/oxitide-app/src/local_art.rs?raw";

/// The sizes both artist-picture CDN families serve (see artwork.ts).
const SHARED_PICTURE_SIZES: CoverSize[] = [160, 320, 750];

describe("CoverSize and the PC's Local cover steps", () => {
  /// Every CoverSize: as a `Record` key list, a size added to the type and
  /// missing here (or the reverse) fails the type check.
  const EVERY_SIZE: Record<CoverSize, true> = {
    80: true,
    160: true,
    320: true,
    480: true,
    640: true,
    750: true,
    1280: true,
  };

  /// `oxiart` and the phone's `/api/art` answer 400 to a size outside
  /// `local_art::SIZES`, and a `local:` ref can be asked for at any CoverSize
  /// (a Local artist's own cover at the hero's 750).
  it("lists the same sizes as local_art::SIZES", () => {
    const declared = /pub const SIZES: \[u32; \d+\] = \[([^\]]*)\];/.exec(localArt);
    expect(declared, "local_art.rs declares SIZES").not.toBeNull();
    const pc = declared![1].split(",").map((size) => Number(size.trim()));
    expect(pc).toEqual(Object.keys(EVERY_SIZE).map(Number));
  });
});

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
    expect(coverUrl("http://example.com/a.jpg", 320)).toBe("http://example.com/a.jpg");
  });

  /// The 1.x full uuid stays byte-identical: the ref path must produce
  /// exactly what the bare-uuid path always has.
  it("keeps the bare dashed uuid's CDN url byte-identical", () => {
    const uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";
    expect(coverUrl(uuid, 640)).toBe(
      "https://resources.tidal.com/images/0f8fad5b/d9cb/469f/a165/70867728950e/640x640.jpg",
    );
  });

  it("builds the same CDN url for a tidal art ref as for its uuid", () => {
    const uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";
    for (const size of [80, 160, 320, 480, 640, 750, 1280] as const) {
      expect(coverUrl(`tidal:${uuid}`, size)).toBe(coverUrl(uuid, size));
    }
    expect(coverUrl(`tidal:${uuid}`, 640)).toBe(
      "https://resources.tidal.com/images/0f8fad5b/d9cb/469f/a165/70867728950e/640x640.jpg",
    );
  });

  it("returns the url of a url art ref", () => {
    const url = "https://images.tidal.com/x/y.jpg";
    expect(coverUrl(`url:${url}`, 320)).toBe(url);
  });

  it("returns empty for any other source", () => {
    expect(coverUrl("jf-a1b2c3:item", 320)).toBe("");
    expect(coverUrl("oxitide:0f8fad5b-d9cb-469f-a165-70867728950e", 320)).toBe("");
  });

  it("returns empty for a url art ref that is not an absolute http(s) url", () => {
    expect(coverUrl("url:cover.jpg", 320)).toBe("");
    expect(coverUrl("url:ftp://images.tidal.com/x.jpg", 320)).toBe("");
  });

  it("returns empty for an id-less ref", () => {
    expect(coverUrl("tidal:", 320)).toBe("");
    expect(coverUrl("url:", 320)).toBe("");
  });
});

describe("coverUrl for local art refs (V2-D30)", () => {
  /// A content hash as the scanner writes it: `a` and 26 base32 characters.
  const ID = "a" + "abcdefghijklmnopqrstuvwxyz";
  const globals = globalThis as {
    __TAURI_INTERNALS__?: { convertFileSrc: (filePath: string, protocol?: string) => string };
  };
  let calls: [string, string | undefined][] = [];

  beforeEach(() => {
    calls = [];
    // WebView2's form of the desktop runtime's convertFileSrc.
    globals.__TAURI_INTERNALS__ = {
      convertFileSrc(filePath, protocol) {
        calls.push([filePath, protocol]);
        return `http://${protocol}.localhost/${encodeURIComponent(filePath)}`;
      },
    };
  });

  afterEach(() => {
    delete globals.__TAURI_INTERNALS__;
  });

  /// The same steps as `local_art::SIZES` on the PC, 750 included: a Local
  /// artist's picture can be one of their covers, asked for at hero size.
  it("asks the runtime for the oxiart URL at each size step", () => {
    const sizes = [80, 160, 320, 480, 640, 750, 1280] as const;
    for (const size of sizes) {
      expect(coverUrl(`local:${ID}`, size)).toBe(`http://oxiart.localhost/${ID}%2F${size}`);
    }
    expect(calls).toEqual(sizes.map((size) => [`${ID}/${size}`, "oxiart"]));
  });

  /// The scanner never writes such an id, but a URL built from one must still parse.
  it("keeps an id with characters that need escaping a well-formed URL", () => {
    const url = coverUrl("local:a b/c?d#e", 320);
    expect(() => new URL(url)).not.toThrow();
    expect(url).toBe("http://oxiart.localhost/a%20b%2Fc%3Fd%23e%2F320");
  });

  it("is empty for a local ref with no id", () => {
    expect(coverUrl("local:", 320)).toBe("");
    expect(calls).toEqual([]);
  });

  /// The phone page imports this module without the desktop runtime, and has no
  /// `oxiart` protocol to load from.
  it("is empty without the desktop runtime, as on the phone page", () => {
    delete globals.__TAURI_INTERNALS__;
    expect(coverUrl(`local:${ID}`, 320)).toBe("");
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
