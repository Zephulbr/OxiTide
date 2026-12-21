import { describe, expect, it } from "vitest";
import type { PageItem } from "./api";
import { albumCardFromSummary, artistCardFromSummary, cardRowFromPageItem } from "./cardRows";

function item(overrides: Partial<PageItem>): PageItem {
  return { id: "1", title: "Thing", item_type: "ALBUM", artwork: null, ...overrides };
}

describe("cardRowFromPageItem", () => {
  it("opens a numeric album id as an album ref and plays it as a collection", () => {
    const row = cardRowFromPageItem(
      item({ id: "42", title: "Record", subtitle: "2019", artwork: "a1b2c3d4-0000-4000-8000-000000000001" }),
    );
    expect(row).toMatchObject({
      shape: "album",
      title: "Record",
      subtitle: "2019",
      art: "tidal:a1b2c3d4-0000-4000-8000-000000000001",
      record: false,
      single: false,
      id: "42",
      route: { name: "album", id: "tidal:42" },
      target: { kind: "album", id: "tidal:42", title: "Record" },
      track: null,
    });
  });

  it("marks albums and EPs as records, and singles as singles", () => {
    expect(cardRowFromPageItem(item({ release_type: "ALBUM" }))).toMatchObject({ record: true, single: false });
    expect(cardRowFromPageItem(item({ release_type: "EP" }))).toMatchObject({ record: true, single: false });
    expect(cardRowFromPageItem(item({ release_type: "SINGLE" }))).toMatchObject({ record: false, single: true });
  });

  it("links the artists the item credits", () => {
    const row = cardRowFromPageItem(
      item({
        item_type: "TRACK",
        id: "9",
        artist_refs: [
          { id: 1, name: "Ann" },
          { id: 2, name: "Ben" },
        ],
      }),
    );
    expect(row.artists).toEqual([
      { ref: "tidal:1", name: "Ann" },
      { ref: "tidal:2", name: "Ben" },
    ]);
  });

  it("plays a numeric track item by its ref, with no collection", () => {
    const row = cardRowFromPageItem(item({ item_type: "TRACK", id: "9" }));
    expect(row.shape).toBe("plain");
    expect(row.track).toBe("tidal:9");
    expect(row.target).toBeNull();
  });

  it("opens an artist without a collection or a track", () => {
    const row = cardRowFromPageItem(item({ item_type: "ARTIST", id: "5", title: "Band" }));
    expect(row).toMatchObject({ shape: "artist", route: { name: "artist", id: "tidal:5" }, target: null, track: null });
  });

  it("opens a playlist by its uuid and keeps the uuid for its collage", () => {
    const row = cardRowFromPageItem(item({ item_type: "PLAYLIST", id: "6c0e1f2a-0000-4000-8000-000000000002" }));
    expect(row.shape).toBe("playlist");
    expect(row.route).toEqual({ name: "playlist", id: "6c0e1f2a-0000-4000-8000-000000000002" });
    expect(row.target).toEqual({
      kind: "playlist",
      id: "6c0e1f2a-0000-4000-8000-000000000002",
      title: "Thing",
    });
    expect(row.id).toBe("6c0e1f2a-0000-4000-8000-000000000002");
  });

  it("opens a mix as a mix collection", () => {
    const row = cardRowFromPageItem(item({ item_type: "MIX", id: "mix-1", title: "Daily" }));
    expect(row.shape).toBe("mix");
    expect(row.target).toEqual({ kind: "mix", id: "mix-1", title: "Daily" });
  });

  it("opens a TIDAL page link by its path, with no collection", () => {
    const row = cardRowFromPageItem(item({ item_type: "PAGE_LINK", id: "pages/genre", api_path: "pages/genre_pop" }));
    expect(row.route).toEqual({ name: "page", path: "pages/genre_pop", title: "Thing" });
    expect(row.target).toBeNull();
    expect(row.track).toBeNull();
  });
});

describe("card rows from the shared summaries", () => {
  it("shows a local album by its ref, with its artists linked and its collection playable", () => {
    expect(
      albumCardFromSummary({
        album: "local:album-1",
        title: "Local LP",
        artist: "Local artist",
        artists: [{ ref: "local:artist-1", name: "Local artist" }],
        art: "local:f3k9a",
        compilation: false,
      }),
    ).toEqual({
      shape: "album",
      title: "Local LP",
      subtitle: "Local artist",
      art: "local:f3k9a",
      artists: [{ ref: "local:artist-1", name: "Local artist" }],
      record: false,
      single: false,
      id: "local:album-1",
      route: { name: "album", id: "local:album-1" },
      target: { kind: "album", id: "local:album-1", title: "Local LP" },
      track: null,
    });
  });

  it("shows a local artist by its ref, with no collection", () => {
    expect(artistCardFromSummary({ artist: "local:artist-1", name: "Local artist" })).toEqual({
      shape: "artist",
      title: "Local artist",
      subtitle: null,
      art: null,
      artists: [],
      record: false,
      single: false,
      id: "local:artist-1",
      route: { name: "artist", id: "local:artist-1" },
      target: null,
      track: null,
    });
  });
});
