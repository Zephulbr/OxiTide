import { describe, expect, it } from "vitest";
import { createTrackInfo } from "./trackInfo.svelte";

const track = { track: "tidal:4", title: "Purple Rain" } as const;

describe("track info requests", () => {
  it("opens and closes a request slot", () => {
    const model = createTrackInfo();
    model.open(track);
    expect(model.request).toEqual({ kind: "tidal", id: 4, title: "Purple Rain" });
    model.close();
    expect(model.request).toBeNull();
  });

  it("opens a local track's own panel, by its ref", () => {
    const model = createTrackInfo();
    model.open({ track: "local:f3k9a", title: "Local" });
    expect(model.request).toEqual({ kind: "local", track: "local:f3k9a", title: "Local" });
  });

  it("opens nothing for a track of a source with no Info panel", () => {
    const model = createTrackInfo();
    model.open({ track: "jellyfin:abc", title: "Remote" });
    expect(model.request).toBeNull();
  });
});
