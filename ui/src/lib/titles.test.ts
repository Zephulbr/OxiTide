import { describe, expect, it } from "vitest";
import { t } from "./i18n.svelte";
import { routeTitle } from "./titles";

describe("routeTitle", () => {
  it("names the Local pages, and a Local folder by its label", () => {
    const titled = (page: string) => t("app.windowTitle", { page });
    expect(routeTitle({ name: "local-albums" })).toBe(titled(t("route.albums")));
    expect(routeTitle({ name: "local-artists" })).toBe(titled(t("route.artists")));
    expect(routeTitle({ name: "local-tracks" })).toBe(titled(t("route.tracks")));
    expect(routeTitle({ name: "local-folders" })).toBe(titled(t("route.folders")));
    expect(routeTitle({ name: "local-tag-health" })).toBe(titled(t("route.tagHealth")));
    expect(routeTitle({ name: "local-mix", id: "genre:jazz" })).toBe(titled(t("route.mix")));
    expect(routeTitle({ name: "local-folder", id: "f1", label: "Jazz" })).toBe(titled("Jazz"));
    expect(routeTitle({ name: "local-folder", id: "f1" })).toBe(titled(t("route.folder")));
  });

  it("names the fixed routes", () => {
    expect(routeTitle({ name: "home" })).toBe("Home · OxiTide");
    expect(routeTitle({ name: "settings" })).toBe("Settings · OxiTide");
    expect(routeTitle({ name: "history", tab: "stats" })).toBe("Stats · OxiTide");
    expect(routeTitle({ name: "history", tab: "recent" })).toBe("History · OxiTide");
  });

  it("uses the section and folder labels", () => {
    expect(routeTitle({ name: "section", source: "home", title: "New releases" })).toBe(
      "New releases · OxiTide",
    );
    expect(routeTitle({ name: "folder", id: "f1", label: "Jazz" })).toBe("Jazz · OxiTide");
    expect(routeTitle({ name: "folder", id: "f1" })).toBe("Folder · OxiTide");
    expect(routeTitle({ name: "folder", id: "f1", label: "" })).toBe("Folder · OxiTide");
  });

  it("gives the Now Playing overlay precedence", () => {
    expect(routeTitle({ name: "home" }, true)).toBe("Now playing · OxiTide");
  });

  it("covers the detail routes", () => {
    expect(routeTitle({ name: "artist-all", id: "tidal:1", tab: "tracks" })).toBe("Artist · OxiTide");
    expect(routeTitle({ name: "album", id: "tidal:1" })).toBe("Album · OxiTide");
    expect(routeTitle({ name: "explore" })).toBe("Explore · OxiTide");
  });
});
