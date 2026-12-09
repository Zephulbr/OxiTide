import { describe, expect, it } from "vitest";
import { pageActive, pageCatalog, routeSourceKey } from "./sidebarPages";

describe("the sidebar's pages", () => {
  it("gives every catalog key a page whose route is its key", () => {
    for (const kind of ["tidal", "local"]) {
      const catalog = pageCatalog(kind)!;
      for (const key of catalog.keys) {
        expect(catalog.pages[key].route).toEqual({ name: key });
        expect(catalog.pages[key].label.length).toBeGreaterThan(0);
      }
    }
    expect(pageCatalog("jellyfin")).toBeUndefined();
  });

  it("keeps Playlists lit on a playlist folder and Folders on a Local folder", () => {
    expect(pageActive(pageCatalog("tidal")!.pages.playlists, { name: "folder", id: "f" })).toBe(true);
    expect(pageActive(pageCatalog("local")!.pages["local-folders"], { name: "local-folder", id: "x" })).toBe(true);
    expect(pageActive(pageCatalog("local")!.pages["local-albums"], { name: "albums" })).toBe(false);
  });
});

describe("the source a route belongs to", () => {
  it("names Local for its pages, its folders and its mixes", () => {
    expect(routeSourceKey({ name: "local-albums" })).toBe("local");
    expect(routeSourceKey({ name: "local-folder", id: "x" })).toBe("local");
    expect(routeSourceKey({ name: "local-mix", id: "recent" })).toBe("local");
  });

  it("follows the ref of an album, artist or radio", () => {
    expect(routeSourceKey({ name: "album", id: "local:abc" })).toBe("local");
    expect(routeSourceKey({ name: "artist", id: "tidal:42" })).toBe("tidal");
    expect(routeSourceKey({ name: "radio", id: "tidal:7" })).toBe("tidal");
  });

  it("names TIDAL for its pages, and none for the shared ones", () => {
    expect(routeSourceKey({ name: "feed" })).toBe("tidal");
    expect(routeSourceKey({ name: "playlist", id: "0f3a" })).toBe("tidal");
    expect(routeSourceKey({ name: "playlist", id: "oxitide:0f3a" })).toBeNull();
    for (const name of ["home", "explore", "settings"] as const) expect(routeSourceKey({ name })).toBeNull();
    expect(routeSourceKey({ name: "history", tab: "stats" })).toBeNull();
  });
});
