import { describe, expect, it } from "vitest";
import type { PageItem, QueueItem, RemoteState } from "../lib/api";
import { fromHistory, fromPageItem, fromQueueItem, fromTrack, toPageInput, toQueueItem } from "./convert";
import { clock, nextRepeat, qualityBadges } from "./nowPlaying";
import { QUEUE_PAGE, QueueCache } from "./queueCache";
import { dropIndex, rowOnScreen, scrollTopFor, visibleRange } from "./queueDrag";
import { hrefFor, parseHash, routeForItem, TABS, tabFor, tabIn, type RemoteRoute } from "./routes";

describe("queue cache", () => {
  it("drops pages when the revision or length changes", () => {
    const cache = new QueueCache();
    expect(cache.sync(0, 250)).toBe(true);
    expect(cache.missing(0, 250)).toEqual([0, 1, 2]);
    cache.set(1, [{ track_id: "tidal:9", title: "x", artist: "", album: "", duration_secs: 1 }], 0);
    expect(cache.get(QUEUE_PAGE)?.track_id).toBe("tidal:9");
    expect(cache.missing(90, 210)).toEqual([0, 2]);
    expect(cache.sync(0, 250)).toBe(false);
    expect(cache.sync(1, 250)).toBe(true);
    expect(cache.get(QUEUE_PAGE)).toBeUndefined();
    expect(cache.set(0, [], 0)).toBe(false);
    expect(cache.missing(0, 0)).toEqual([]);
  });
});

describe("queue drag and window", () => {
  it("drops on whole rows within the queue", () => {
    expect(dropIndex(5, 130, 64, 10)).toBe(7);
    expect(dropIndex(5, -500, 64, 10)).toBe(0);
    expect(dropIndex(5, 5000, 64, 10)).toBe(9);
    expect(dropIndex(5, 20, 64, 10)).toBe(5);
  });

  it("renders only rows near the viewport", () => {
    expect(visibleRange(0, 640, 64, 10_000, 4)).toEqual({ from: 0, to: 14 });
    expect(visibleRange(64_000, 640, 64, 10_000, 4)).toEqual({ from: 996, to: 1014 });
    expect(visibleRange(-300, 640, 64, 5, 4)).toEqual({ from: 0, to: 5 });
  });

  it("opens with the current row near the top, one row above it", () => {
    expect(scrollTopFor(10, 64, 120)).toBe(120 + 9 * 64);
    expect(scrollTopFor(0, 64, 120)).toBe(56);
    expect(scrollTopFor(0, 64, 20)).toBe(0);
  });

  it("tells whether a row is on screen", () => {
    // The list starts at 100px in a scroller of 676px.
    expect(rowOnScreen(5, 64, 100, 0, 676)).toBe(true);
    expect(rowOnScreen(9, 64, 100, 0, 676)).toBe(false);
    expect(rowOnScreen(5, 64, 100, 1000, 676)).toBe(false);
    expect(rowOnScreen(20, 64, 100, 1000, 676)).toBe(true);
  });
});

describe("routes", () => {
  it("round-trips every route", () => {
    const routes: RemoteRoute[] = [
      { name: "now" },
      { name: "queue" },
      { name: "search" },
      { name: "home" },
      { name: "library" },
      { name: "favorites", kind: "tracks" },
      { name: "favorites", kind: "mixes" },
      { name: "playlists", folder: "abc-123" },
      { name: "album", id: 42 },
      { name: "artist", id: 7 },
      { name: "playlist", id: "1f2e-3d" },
      { name: "mix", id: "0123abc" },
      { name: "page", path: "pages/genre_hip_hop", title: "Hip-Hop" },
      { name: "page", path: "pages/single-module-page/abc-1/4/77/1", title: "Dance / Électro 100%" },
    ];
    for (const route of routes) expect(parseHash(hrefFor(route))).toEqual(route);
  });

  it("falls back to Home on junk", () => {
    expect(parseHash("")).toEqual({ name: "home" });
    expect(parseHash("#/album/abc")).toEqual({ name: "home" });
    expect(parseHash("#/nope")).toEqual({ name: "home" });
    expect(parseHash("#p=token")).toEqual({ name: "home" });
    expect(parseHash("#/playlist/%E0%A4%A")).toEqual({ name: "home" });
    for (const bad of ["#/page", "#/page/..%2Fusers%2F1/X", "#/page/x%3Fy=1/X"]) {
      expect(parseHash(bad)).toEqual({ name: "home" });
    }
  });

  it("opens the Library for the lists that are its own shelves now", () => {
    for (const old of ["#/favorites/albums", "#/favorites/artists", "#/playlists", "#/playlists/root", "#/local/albums", "#/local/artists"]) {
      expect(parseHash(old), old).toEqual({ name: "library" });
    }
  });

  it("maps feed items and tabs", () => {
    const item = (item_type: string, id: string): PageItem => ({ id, title: "t", item_type });
    expect(routeForItem(item("ALBUM", "12"))).toEqual({ name: "album", id: 12 });
    expect(routeForItem(item("PLAYLIST", "uuid-x"))).toEqual({ name: "playlist", id: "uuid-x" });
    expect(routeForItem(item("MIX", "m1"))).toEqual({ name: "mix", id: "m1" });
    expect(routeForItem(item("ARTIST", "3"))).toEqual({ name: "artist", id: 3 });
    expect(routeForItem(item("TRACK", "5"))).toBeNull();
  });

  it("knows the tab a page opened by its address lies over", () => {
    expect(tabFor({ name: "favorites", kind: "tracks" })).toBe("#/library");
    expect(tabFor({ name: "playlists", folder: "abc-123" })).toBe("#/library");
    expect(tabFor({ name: "local-artist", id: "x" })).toBe("#/library");
    expect(tabFor({ name: "page", path: "pages/genre_jazz", title: "Jazz" })).toBe("#/explore");
    expect(tabFor({ name: "history" })).toBe("#/library");
    expect(TABS.map((tab) => tabIn(parseHash(`#/${tab}`)))).toEqual([...TABS]);
    // Search is part of Explore, and Home has three lists.
    expect(tabIn({ name: "search" })).toBe("explore");
    expect(tabIn({ name: "mixes" })).toBe("home");
    expect(tabIn({ name: "album", id: 1 })).toBeNull();
  });

  it("opens page links, whatever row they sit in", () => {
    const link: PageItem = { id: "", title: "Jazz", item_type: "PAGE_LINKS", api_path: "pages/genre_jazz" };
    expect(routeForItem(link)).toEqual({ name: "page", path: "pages/genre_jazz", title: "Jazz" });
    expect(routeForItem({ ...link, api_path: "users/1" })).toBeNull();
  });
});

describe("conversions", () => {
  const COVER = "0f8fad5b-d9cb-469f-a165-70867728950e";

  it("keeps complete metadata for instant playback", () => {
    const row = fromTrack({
      id: 1,
      title: "T",
      duration: 200,
      artists: [{ id: 5, name: "A" }],
      album: { id: 9, title: "B", cover: COVER },
      trackNumber: 1,
      volumeNumber: 1,
      explicit: true,
    });
    expect(row).toMatchObject({ artistId: 5, albumId: 9, cover: `tidal:${COVER}` });
    expect(toPageInput(row)).toEqual({
      id: 1,
      title: "T",
      artists: ["A"],
      album: "B",
      duration: 200,
      cover: `tidal:${COVER}`,
      explicit: true,
    });
    expect(toQueueItem(row)).toEqual({
      track_id: "tidal:1",
      title: "T",
      artist: "A",
      album: "B",
      duration_secs: 200,
      cover: `tidal:${COVER}`,
      artist_refs: [{ ref: "tidal:5", name: "A" }],
      album_id: "tidal:9",
    });
  });

  it("keeps the links of a queue's row, to TIDAL and to the PC's files", () => {
    const row = (artist: QueueItem["track_id"], album: QueueItem["track_id"]): QueueItem => ({
      track_id: "local:t1",
      title: "T",
      artist: "A",
      album: "B",
      duration_secs: 200,
      cover: null,
      artist_refs: [{ ref: artist, name: "A" }],
      album_id: album,
    });
    expect(fromQueueItem(row("tidal:5", "tidal:9"))).toMatchObject({
      albumRoute: { name: "album", id: 9 },
      artistRoute: { name: "artist", id: 5 },
    });
    expect(fromQueueItem(row("local:band1", "local:rec1"))).toMatchObject({
      albumRoute: { name: "local-album", id: "rec1" },
      artistRoute: { name: "local-artist", id: "band1" },
    });
    expect(toQueueItem(fromQueueItem(row("local:band1", "local:rec1")))).toEqual(row("local:band1", "local:rec1"));
  });

  it("plays feed tracks through their own payload", () => {
    const row = fromPageItem({ id: "7", title: "T", item_type: "TRACK", artists: ["X"], duration: 90 });
    expect(toPageInput(row)).toMatchObject({ id: 7, artists: ["X"], duration: 90 });
  });

  it("leaves a row from another source without a TIDAL payload", () => {
    const row = fromHistory({
      track_id: "local:f3k9a",
      title: "T",
      artist: "A",
      album: "",
      duration_secs: 90,
      started_at: 0,
      listened_ms: 0,
      completed: true,
    });
    expect(toPageInput(row)).toBeNull();
  });
});

describe("now playing helpers", () => {
  const base = { current: { audioQuality: "max" }, stream: { sampleRate: 96000, bitDepth: 24 } };
  it("labels quality", () => {
    expect(qualityBadges(base as unknown as RemoteState)).toEqual({ label: "MAX", detail: "24-bit / 96 kHz" });
    expect(
      qualityBadges({ current: { audioQuality: "high" }, stream: { sampleRate: 44100, bitDepth: 0 } } as unknown as RemoteState),
    ).toEqual({ label: "AAC", detail: "44.1 kHz" });
    expect(qualityBadges({ current: null, stream: null } as unknown as RemoteState)).toBeNull();
  });

  it("cycles repeat and formats time", () => {
    expect(nextRepeat("off")).toBe("all");
    expect(nextRepeat("all")).toBe("one");
    expect(nextRepeat("one")).toBe("off");
    expect(clock(61_900)).toBe("1:01");
  });
});
