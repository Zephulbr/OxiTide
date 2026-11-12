import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Track } from "./api";
import { clearSuggestCache } from "./homeSuggest";
import { albumRoute, goToTargets, primaryArtistRoute } from "./queueLinks";

const resolved: Track = {
  id: 1,
  title: "T",
  duration: 1,
  artists: [{ id: 30, name: "Primary" }, { id: 31, name: "Feat" }],
  album: { id: 40, title: "LP" },
  trackNumber: 1,
  volumeNumber: 1,
  explicit: false,
};

beforeEach(() => clearSuggestCache());

describe("queue link routes", () => {
  it("uses the item's own refs without a lookup", async () => {
    const getTrack = vi.fn();
    const item = {
      track_id: "tidal:1" as const,
      artist: "A",
      artist_refs: [{ ref: "tidal:5" as const, name: "A" }],
      album_id: "tidal:6" as const,
    };
    expect(await albumRoute(item, getTrack)).toEqual({ name: "album", id: "tidal:6" });
    expect(await primaryArtistRoute(item, getTrack)).toEqual({ name: "artist", id: "tidal:5" });
    expect(getTrack).not.toHaveBeenCalled();
  });

  it("resolves an id-less item once, through the session cache", async () => {
    const getTrack = vi.fn(async () => resolved);
    const item = { track_id: "tidal:1" as const, artist: "Primary, Feat" };
    expect(await albumRoute(item, getTrack)).toEqual({ name: "album", id: "tidal:40" });
    expect(await primaryArtistRoute(item, getTrack)).toEqual({ name: "artist", id: "tidal:30" });
    expect(getTrack).toHaveBeenCalledTimes(1);
  });

  it("gives null when the lookup fails", async () => {
    const getTrack = vi.fn(async () => {
      throw new Error("offline");
    });
    expect(await albumRoute({ track_id: "tidal:1" as const, artist: "A" }, getTrack)).toBeNull();
  });

  /// Another source has no TIDAL catalogue to resolve through, so an item
  /// without its own refs gets no link.
  it("never resolves a ref from another source", async () => {
    const getTrack = vi.fn();
    expect(await albumRoute({ track_id: "local:f3k9a", artist: "A" }, getTrack)).toBeNull();
    expect(await primaryArtistRoute({ track_id: "local:f3k9a", artist: "A" }, getTrack)).toBeNull();
    expect(getTrack).not.toHaveBeenCalled();
  });
});

describe("goToTargets", () => {
  it("offers one entry per known artist and the album", () => {
    const go = vi.fn();
    const targets = goToTargets(
      {
        track_id: "tidal:1" as const,
        artist: "A, B",
        artist_refs: [
          { ref: "tidal:1" as const, name: "A" },
          { ref: "tidal:2" as const, name: "B" },
        ],
        album_id: "tidal:3" as const,
      },
      go,
      vi.fn(),
    );
    expect(targets.goToArtists.map((a) => a.name)).toEqual(["A", "B"]);
    targets.goToArtists[1].open();
    expect(go).toHaveBeenCalledWith({ name: "artist", id: "tidal:2" });
  });

  it("offers a resolving artist entry and no album for a bare item without one", async () => {
    const go = vi.fn();
    const targets = goToTargets(
      { track_id: "tidal:1" as const, artist: "Primary, Feat", album: "" },
      go,
      vi.fn(async () => resolved),
    );
    expect(targets.goToAlbum).toBeUndefined();
    expect(targets.goToArtists.map((a) => a.name)).toEqual(["Primary, Feat"]);
    targets.goToArtists[0].open();
    await vi.waitFor(() => expect(go).toHaveBeenCalledWith({ name: "artist", id: "tidal:30" }));
  });
});
