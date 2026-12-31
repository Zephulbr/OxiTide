import { describe, expect, it, vi } from "vitest";
import type { AlbumSummary, ArtistSummary, SourceInfo, TrackSummary } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import { art, fromSummary, fromTrack, localAlbumTile, localArtistTile, localCoverUrl } from "./convert";
import { PagedItems } from "./paged.svelte";
import { hrefFor, localRoute, parseHash, tabFor, type RemoteRoute } from "./routes";
import { localBrowsable, sourcesKey, tidalBrowsable } from "./sources";

/// A content hash in the form the scanner writes: `a` and 26 base32 characters.
const HASH = "aabcdefghijklmnopqrstuvwxy2";

function summary(id: string, patch: Partial<TrackSummary> = {}): TrackSummary {
  return {
    track: `local:${id}`,
    title: `Song ${id}`,
    artist: "Band",
    artists: [{ ref: "local:band1", name: "Band" }],
    album: "Record",
    album_ref: "local:rec1",
    duration_secs: 200,
    art: `local:${HASH}`,
    available: true,
    ...patch,
  };
}

describe("the phone's Local routes", () => {
  it("round-trips the four routes through the hash", () => {
    const routes: RemoteRoute[] = [
      { name: "local-albums" },
      { name: "local-artists" },
      { name: "local-album", id: "rec1" },
      { name: "local-artist", id: "band_2-x" },
    ];
    for (const route of routes) expect(parseHash(hrefFor(route))).toEqual(route);
    expect(hrefFor({ name: "local-album", id: "rec1" })).toBe("#/local/album/rec1");
  });

  it("refuses an id that is not a plain token, and a bad escape, as Now Playing", () => {
    for (const hash of [
      "#/local/album/",
      "#/local/album/..%2F..%2Fx",
      "#/local/album/a b",
      "#/local/album/%E0%A4%A",
      `#/local/album/${"x".repeat(81)}`,
      "#/local/album/a/b",
      "#/local/albums/extra",
      "#/local/tracks",
      "#/local",
    ]) {
      expect(parseHash(hash), hash).toEqual({ name: "home" });
    }
  });

  it("builds a route only from a Local ref with a token id, and sits under the Library tab", () => {
    expect(localRoute("album", "local:rec1")).toEqual({ name: "local-album", id: "rec1" });
    expect(localRoute("artist", "local:band1")).toEqual({ name: "local-artist", id: "band1" });
    expect(localRoute("album", "tidal:12")).toBeNull();
    expect(localRoute("album", "local:")).toBeNull();
    expect(localRoute("album", "local:a/b")).toBeNull();
    expect(localRoute("album", "nocolon")).toBeNull();
    for (const route of [
      { name: "local-albums" },
      { name: "local-artist", id: "x" },
    ] as RemoteRoute[]) {
      expect(tabFor(route)).toBe("#/library");
    }
  });
});

describe("the sources the tabs were built from", () => {
  it("change with a source's state, not with what else is said of it", () => {
    const tidal = { key: "tidal", state: "ready" } as SourceInfo;
    const local = { key: "local", state: "ready" } as SourceInfo;
    expect(sourcesKey([tidal, local])).toBe(sourcesKey([{ ...tidal }, { ...local }]));
    expect(sourcesKey([tidal, local])).not.toBe(sourcesKey([tidal]));
    expect(sourcesKey([tidal])).not.toBe(sourcesKey([{ ...tidal, state: "signed_out" } as SourceInfo]));
  });
});

describe("the phone's cover helper", () => {
  it("serves a Local cover through the PC's art route, by hash and size, never a path", () => {
    expect(art(`local:${HASH}`, 320)).toBe(`/api/art/${HASH}?s=320`);
    expect(art(`local:${HASH}`, 640)).toBe(`/api/art/${HASH}?s=640`);
    expect(localCoverUrl(HASH, 80)).toBe(`/api/art/${HASH}?s=80`);
  });

  it("gives no URL for a Local id that is not a content hash", () => {
    for (const id of ["", "abc", "../../etc/passwd", `${HASH}/640`, HASH.toUpperCase(), `${HASH}x`, "C:\\x.jpg"]) {
      expect(art(`local:${id}`, 320), id).toBe("");
    }
  });

  it("keeps TIDAL's CDN URLs and never turns a TIDAL ref into an art route", () => {
    const uuid = "660f113b-e63f-4c2b-a021-33350ca6948b";
    expect(art(`tidal:${uuid}`, 320)).toBe("https://resources.tidal.com/images/660f113b/e63f/4c2b/a021/33350ca6948b/320x320.jpg");
    expect(art(uuid, 640)).toBe("https://resources.tidal.com/images/660f113b/e63f/4c2b/a021/33350ca6948b/640x640.jpg");
    expect(art("url:https://images.tidal.com/x", 320)).toBe("https://images.tidal.com/x");
    expect(art(null)).toBe("");
    expect(art(undefined)).toBe("");
    expect(art(`tidal:${uuid}`)).not.toContain("/api/art");
  });
});

describe("Local rows and tiles", () => {
  it("turns a track summary into a row with Local routes and its availability", () => {
    const row = fromSummary(summary("t1", { explicit: true, available: false }));
    expect(row).toMatchObject({
      trackId: "local:t1",
      title: "Song t1",
      artist: "Band",
      album: "Record",
      cover: `local:${HASH}`,
      duration: 200,
      explicit: true,
      available: false,
      albumRoute: { name: "local-album", id: "rec1" },
      artistRoute: { name: "local-artist", id: "band1" },
    });
    const bare = fromSummary({ ...summary("t2"), art: undefined, album: undefined, album_ref: undefined, artists: [] });
    expect(bare).toMatchObject({ cover: null, album: "", albumRoute: null, artistRoute: null, explicit: false });
  });

  it("makes album and artist tiles that open their pages", () => {
    const album: AlbumSummary = {
      album: "local:rec1",
      title: "Record",
      artist: "Band",
      year: 1999,
      art: `local:${HASH}`,
      compilation: false,
    };
    expect(localAlbumTile(album)).toMatchObject({
      title: "Record",
      subtitle: "Band · 1999",
      image: `/api/art/${HASH}?s=320`,
      round: false,
      route: { name: "local-album", id: "rec1" },
    });
    const artist: ArtistSummary = { artist: "local:band1", name: "Band" };
    expect(localArtistTile(artist)).toMatchObject({
      title: "Band",
      image: "",
      round: true,
      route: { name: "local-artist", id: "band1" },
    });
  });
});

function info(key: string, state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: false, tag_editing: false },
  };
}

describe("which sources the phone offers", () => {
  it("offers Local when it is ready or its drives are away, and not otherwise", () => {
    expect(localBrowsable([info("tidal", "ready"), info("local", "ready")])).toBe(true);
    expect(localBrowsable([info("local", "unavailable")])).toBe(true);
    for (const state of ["disabled", "needs_setup", "error", "signed_out", "offline"] as const) {
      expect(localBrowsable([info("local", state)]), state).toBe(false);
    }
    expect(localBrowsable([info("tidal", "ready")])).toBe(false);
    expect(localBrowsable(null)).toBe(false);
  });

  it("offers TIDAL unless it is known to be off or signed out", () => {
    expect(tidalBrowsable(null)).toBe(true);
    expect(tidalBrowsable([info("tidal", "ready"), info("local", "ready")])).toBe(true);
    expect(tidalBrowsable([info("tidal", "offline")])).toBe(true);
    expect(tidalBrowsable([info("tidal", "signed_out"), info("local", "ready")])).toBe(false);
    expect(tidalBrowsable([info("tidal", "disabled"), info("local", "ready")])).toBe(false);
  });
});

describe("a paged Local list", () => {
  it("appends pages, advances by what arrived and ends on an empty page", async () => {
    const calls: [number, number][] = [];
    const rows = ["a", "b", "c"];
    const list = new PagedItems<string>(async (offset, limit) => {
      calls.push([offset, limit]);
      return { items: rows.slice(offset, offset + 2), total: rows.length + 1 };
    }, 2);
    await list.first();
    expect(list.items).toEqual(["a", "b"]);
    await list.more();
    expect(list.items).toEqual(["a", "b", "c"]);
    expect(list.total).toBe(4);
    await list.more();
    expect(list.items).toEqual(["a", "b", "c"]);
    expect(list.total, "an empty page ends the list").toBe(3);
    expect(calls).toEqual([
      [0, 2],
      [2, 2],
      [3, 2],
    ]);
  });
});

function fakeApi() {
  return {
    playTracks: vi.fn(async () => {}),
    playPageItems: vi.fn(async () => {}),
    queueAdd: vi.fn(async () => {}),
  };
}

function actionsOver(api: ReturnType<typeof fakeApi>) {
  return new RemoteActions(api as unknown as RemoteApi);
}

describe("playing and queueing from the phone", () => {
  it("plays a Local list by ref, leaves out a track whose drive is away and keeps the start on its row", async () => {
    const api = fakeApi();
    const actions = actionsOver(api);
    const rows = [
      fromSummary(summary("t1")),
      fromSummary(summary("t2", { available: false })),
      fromSummary(summary("t3")),
    ];
    await actions.play(rows, 1, true);
    expect(api.playPageItems).not.toHaveBeenCalled();
    expect(api.playTracks).toHaveBeenCalledTimes(1);
    const [items, start, shuffle] = api.playTracks.mock.calls[0] as unknown as [{ track_id: string }[], number, boolean];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1", "local:t3"]);
    expect(start, "the unavailable row's slot goes to the next row that can play").toBe(1);
    expect(shuffle).toBe(true);
    await actions.play(rows, 2);
    expect((api.playTracks.mock.calls[1] as unknown as [unknown, number])[1]).toBe(1);
    await actions.play(rows, 0);
    expect((api.playTracks.mock.calls[2] as unknown as [unknown, number])[1]).toBe(0);
  });

  it("says so when no track of a Local list can play", async () => {
    const api = fakeApi();
    const actions = actionsOver(api);
    await actions.play([fromSummary(summary("t1", { available: false }))]);
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(actions.toast).not.toBe("");
  });

  it("keeps TIDAL lists on their own route", async () => {
    const api = fakeApi();
    const actions = actionsOver(api);
    await actions.play([
      fromTrack({ id: 5, title: "T", artists: [{ id: 1, name: "A" }], duration: 10, explicit: false } as never),
    ]);
    expect(api.playPageItems).toHaveBeenCalledTimes(1);
    expect(api.playTracks).not.toHaveBeenCalled();
  });

  it("queues only the Local tracks that can play", async () => {
    const api = fakeApi();
    const actions = actionsOver(api);
    await actions.enqueue([fromSummary(summary("t1")), fromSummary(summary("t2", { available: false }))]);
    const [items] = api.queueAdd.mock.calls[0] as unknown as [{ track_id: string }[]];
    expect(items.map((item) => item.track_id)).toEqual(["local:t1"]);
    await actions.enqueue([fromSummary(summary("t2", { available: false }))]);
    expect(api.queueAdd).toHaveBeenCalledTimes(1);
  });

  it("offers Go to album and Go to artist from a Local row's routes", () => {
    const actions = actionsOver(fakeApi());
    actions.openTrack(fromSummary(summary("t1")));
    const labels = actions.sheet?.items.map((item) => item.label) ?? [];
    expect(labels).toContain("Go to album");
    expect(labels).toContain("Go to artist");
    // Nothing TIDAL-only is offered for a Local row.
    expect(labels).not.toContain("Track radio");
    expect(labels).not.toContain("Add to playlist");
  });
});
