import { describe, expect, it } from "vitest";
import { createTrackInfo } from "./trackInfo.svelte";

const track = { track: "tidal:4", title: "Purple Rain" } as const;

describe("track info requests", () => {
  it("opens and closes a request slot", () => {
    const model = createTrackInfo();
    model.open(track);
    expect(model.request).toEqual({ id: 4, title: "Purple Rain" });
    model.close();
    expect(model.request).toBeNull();
  });

  it("opens nothing for a track another source owns", () => {
    const model = createTrackInfo();
    model.open({ track: "local:f3k9a", title: "Local" });
    expect(model.request).toBeNull();
  });
});
