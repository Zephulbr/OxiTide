import { describe, expect, it } from "vitest";
import {
  artRefFromLegacy,
  isRef,
  makeRef,
  parseRef,
  playlistRefFromLegacy,
  refId,
  refSeed,
  refSource,
  tidalArtistLinks,
  tidalDtoRef,
  tidalId,
  tidalRef,
  trackRefFromLegacy,
  type Ref,
} from "./refs";

const UUID = "0f8fad5b-d9cb-469f-a165-70867728950e";
const UPPER_UUID = UUID.toUpperCase();
const OXITIDE_PLAYLIST = "oxitide:6f1c9b2a-1d3e-4f5a-8b6c-7d8e9f0a1b2c";
const IMAGE_URL = "https://images.tidal.com/x/y.jpg";

/// The shared vectors table in the plan (T1, "Shared test vectors"): every
/// row that reads a canonical ref or a 1.x shape.
const INVALID_REFS = [":x", "tidal:", "Tidal:1", "1bad:x", "http:x", "not a ref"];

describe("parseRef", () => {
  it("reads a tidal track ref", () => {
    expect(parseRef("tidal:77646170")).toEqual({ source: "tidal", id: "77646170" });
  });

  it("splits at the first colon and keeps the rest in the id", () => {
    expect(parseRef("jf-a1b2c3:item:with:colons")).toEqual({
      source: "jf-a1b2c3",
      id: "item:with:colons",
    });
  });

  it("reads a url art ref", () => {
    expect(parseRef(`url:${IMAGE_URL}`)).toEqual({ source: "url", id: IMAGE_URL });
  });

  it("accepts a 32-character source key and rejects a longer one", () => {
    const longest = `a${"b".repeat(31)}`;
    expect(parseRef(`${longest}:1`)).toEqual({ source: longest, id: "1" });
    expect(parseRef(`a${"b".repeat(32)}:1`)).toBeNull();
  });

  it("rejects empty, colonless and malformed refs", () => {
    for (const value of ["", ...INVALID_REFS]) expect(parseRef(value)).toBeNull();
  });

  /// `http` and `https` would be ambiguous with the absolute URLs 1.x stored
  /// in ref positions.
  it("never reads http or https as a source", () => {
    expect(parseRef("http:x")).toBeNull();
    expect(parseRef(`https:${IMAGE_URL}`)).toBeNull();
    expect(parseRef(IMAGE_URL)).toBeNull();
  });
});

describe("makeRef", () => {
  it("builds a ref from a source and id", () => {
    expect(makeRef("tidal", "77646170")).toBe("tidal:77646170");
    expect(makeRef("jf-a1b2c3", "item:with:colons")).toBe("jf-a1b2c3:item:with:colons");
  });

  it("allows the reserved url and oxitide sources", () => {
    expect(makeRef("url", IMAGE_URL)).toBe(`url:${IMAGE_URL}`);
    expect(makeRef("oxitide", UUID)).toBe(`oxitide:${UUID}`);
  });

  it("rejects an empty id or an invalid source key", () => {
    expect(makeRef("tidal", "")).toBeNull();
    expect(makeRef("", "1")).toBeNull();
    expect(makeRef("Tidal", "1")).toBeNull();
    expect(makeRef("1bad", "1")).toBeNull();
    expect(makeRef("http", IMAGE_URL)).toBeNull();
    expect(makeRef("https", IMAGE_URL)).toBeNull();
    expect(makeRef(`a${"b".repeat(32)}`, "1")).toBeNull();
  });
});

describe("refSource and refId", () => {
  it("reads the two halves of a ref", () => {
    expect(refSource("tidal:77646170")).toBe("tidal");
    expect(refId("tidal:77646170")).toBe("77646170");
  });

  it("keeps colons inside the id", () => {
    expect(refSource("jf-a1b2c3:item:with:colons")).toBe("jf-a1b2c3");
    expect(refId("jf-a1b2c3:item:with:colons")).toBe("item:with:colons");
    expect(refSource(`url:${IMAGE_URL}`)).toBe("url");
    expect(refId(`url:${IMAGE_URL}`)).toBe(IMAGE_URL);
  });

  it("returns empty halves for a value without a colon", () => {
    expect(refSource("not a ref" as Ref)).toBe("");
    expect(refId("not a ref" as Ref)).toBe("");
  });
});

describe("tidalRef", () => {
  it("builds tidal refs from numbers and digit strings", () => {
    expect(tidalRef(77646170)).toBe("tidal:77646170");
    expect(tidalRef("77646170")).toBe("tidal:77646170");
    expect(tidalRef(0)).toBe("tidal:0");
  });

  it("rejects anything that is not a numeric id", () => {
    expect(tidalRef("")).toBeNull();
    expect(tidalRef("12a")).toBeNull();
    expect(tidalRef("1.5")).toBeNull();
    expect(tidalRef(UUID)).toBeNull();
    expect(tidalRef(-1)).toBeNull();
    expect(tidalRef(1.5)).toBeNull();
    expect(tidalRef(Number.NaN)).toBeNull();
    expect(tidalRef(Number.POSITIVE_INFINITY)).toBeNull();
    expect(tidalRef(Number.MAX_SAFE_INTEGER + 1)).toBeNull();
  });
});

describe("tidalId", () => {
  it("returns a tidal ref's numeric id", () => {
    expect(tidalId("tidal:77646170")).toBe(77646170);
    expect(tidalId("tidal:007")).toBe(7);
  });

  it("has no number for another source", () => {
    expect(tidalId("local:f3k9a")).toBeNull();
    expect(tidalId(`url:${IMAGE_URL}`)).toBeNull();
    expect(tidalId(OXITIDE_PLAYLIST)).toBeNull();
  });

  it("has no number for a non-numeric tidal id", () => {
    expect(tidalId(`tidal:${UUID}`)).toBeNull();
    expect(tidalId("tidal:1e3")).toBeNull();
    expect(tidalId("tidal:-1")).toBeNull();
    expect(tidalId("tidal: 1")).toBeNull();
  });

  it("has no number when the id is not a safe integer", () => {
    expect(tidalId("tidal:9007199254740993")).toBeNull();
  });

  it("has no number for a malformed ref", () => {
    expect(tidalId("tidal:" as Ref)).toBeNull();
    expect(tidalId("not a ref" as Ref)).toBeNull();
  });
});

describe("isRef", () => {
  it("accepts every canonical shape", () => {
    for (const value of [
      "tidal:77646170",
      "local:f3k9a",
      "jf-a1b2c3:item:with:colons",
      `url:${IMAGE_URL}`,
      OXITIDE_PLAYLIST,
    ]) {
      expect(isRef(value)).toBe(true);
    }
  });

  it("rejects malformed refs and non-strings", () => {
    for (const value of ["", ...INVALID_REFS]) expect(isRef(value)).toBe(false);
    for (const value of [1, null, undefined, {}, [], IMAGE_URL]) expect(isRef(value)).toBe(false);
  });
});

describe("trackRefFromLegacy", () => {
  it("keeps a canonical track ref", () => {
    expect(trackRefFromLegacy("tidal:77646170")).toBe("tidal:77646170");
    expect(trackRefFromLegacy("local:f3k9a")).toBe("local:f3k9a");
  });

  it("converts a 1.x numeric id, as a number or a map key", () => {
    expect(trackRefFromLegacy(77646170)).toBe("tidal:77646170");
    expect(trackRefFromLegacy("77646170")).toBe("tidal:77646170");
  });

  it("reads a source key with dashes and a colon-bearing id", () => {
    expect(trackRefFromLegacy("jf-a1b2c3:item:with:colons")).toBe("jf-a1b2c3:item:with:colons");
  });

  /// A dashed UUID is a playlist/art id; it is not a track id (V2-D34).
  it("rejects a UUID", () => {
    expect(trackRefFromLegacy(UUID)).toBeNull();
  });

  it("rejects malformed refs", () => {
    for (const value of ["", ...INVALID_REFS]) expect(trackRefFromLegacy(value)).toBeNull();
  });

  it("rejects numbers that are not a track id", () => {
    expect(trackRefFromLegacy(-1)).toBeNull();
    expect(trackRefFromLegacy(1.5)).toBeNull();
    expect(trackRefFromLegacy(Number.NaN)).toBeNull();
    expect(trackRefFromLegacy(Number.POSITIVE_INFINITY)).toBeNull();
    expect(trackRefFromLegacy(Number.MAX_SAFE_INTEGER + 1)).toBeNull();
  });
});

describe("artRefFromLegacy", () => {
  it("turns a dashed UUID into a tidal art ref", () => {
    expect(artRefFromLegacy(UUID)).toBe(`tidal:${UUID}`);
  });

  it("accepts a UUID in any case", () => {
    expect(artRefFromLegacy(UPPER_UUID)).toBe(`tidal:${UPPER_UUID}`);
  });

  it("turns an absolute http(s) url into a url art ref", () => {
    expect(artRefFromLegacy(IMAGE_URL)).toBe(`url:${IMAGE_URL}`);
    expect(artRefFromLegacy("http://images.tidal.com/x.jpg")).toBe(
      "url:http://images.tidal.com/x.jpg",
    );
  });

  it("keeps canonical art refs", () => {
    expect(artRefFromLegacy(`tidal:${UUID}`)).toBe(`tidal:${UUID}`);
    expect(artRefFromLegacy(`url:${IMAGE_URL}`)).toBe(`url:${IMAGE_URL}`);
  });

  it("reads null and missing covers as none", () => {
    expect(artRefFromLegacy(null)).toBeNull();
    expect(artRefFromLegacy(undefined)).toBeNull();
    expect(artRefFromLegacy("")).toBeNull();
  });

  it("rejects a UUID without dashes or with the wrong shape", () => {
    expect(artRefFromLegacy(UUID.replace(/-/g, ""))).toBeNull();
    expect(artRefFromLegacy("0f8fad5b-d9cb-469f-a165-70867728950")).toBeNull();
    expect(artRefFromLegacy("0f8fad5b-d9cb-469f-a165-70867728950e0")).toBeNull();
    expect(artRefFromLegacy("0f8fad5b-d9cb-469f-a165-7086772895zz")).toBeNull();
  });

  it("rejects relative paths and malformed refs", () => {
    expect(artRefFromLegacy("cover.jpg")).toBeNull();
    expect(artRefFromLegacy("/art/cover.jpg")).toBeNull();
    for (const value of ["", ...INVALID_REFS]) expect(artRefFromLegacy(value)).toBeNull();
  });
});

describe("tidalDtoRef", () => {
  it("prefixes a DTO's own id without validating it", () => {
    expect(tidalDtoRef(77646170)).toBe("tidal:77646170");
    expect(tidalDtoRef(0)).toBe("tidal:0");
  });
});

describe("tidalArtistLinks", () => {
  it("maps TIDAL DTO artists to ArtistLink refs", () => {
    expect(tidalArtistLinks([{ id: 56, name: "A" }])).toEqual([{ ref: "tidal:56", name: "A" }]);
  });
});

describe("refSeed", () => {
  /// The seek bar's wave is derived from the seed; a TIDAL track must draw
  /// exactly the shape it drew from its bare numeric id.
  it("keeps a TIDAL ref's numeric id as the seed", () => {
    expect(refSeed("tidal:77646170")).toBe(77646170);
  });

  it("hashes another source into a stable positive number", () => {
    expect(refSeed("local:f3k9a")).toBe(refSeed("local:f3k9a"));
    expect(refSeed("local:f3k9a")).toBeGreaterThanOrEqual(0);
    expect(refSeed("local:f3k9a")).not.toBe(refSeed("local:other"));
  });
});

describe("playlistRefFromLegacy", () => {  it("turns a TIDAL playlist UUID into a tidal ref", () => {
    expect(playlistRefFromLegacy(UUID)).toBe(`tidal:${UUID}`);
  });

  it("keeps an OxiTide playlist ref", () => {
    expect(playlistRefFromLegacy(OXITIDE_PLAYLIST)).toBe(OXITIDE_PLAYLIST);
    expect(parseRef(OXITIDE_PLAYLIST)?.source).toBe("oxitide");
  });

  it("keeps a canonical TIDAL playlist ref", () => {
    expect(playlistRefFromLegacy(`tidal:${UUID}`)).toBe(`tidal:${UUID}`);
  });

  it("rejects a bare track id", () => {
    expect(playlistRefFromLegacy("77646170")).toBeNull();
  });

  it("rejects malformed refs", () => {
    for (const value of ["", ...INVALID_REFS]) expect(playlistRefFromLegacy(value)).toBeNull();
  });
});
