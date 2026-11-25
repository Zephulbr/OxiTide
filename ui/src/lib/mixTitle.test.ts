import { describe, expect, it } from "vitest";
import type { LocalMixShelf } from "./api";
import { mixTitle } from "./mixTitle";

function mix(kind: LocalMixShelf["kind"], parts: LocalMixShelf["parts"] = {}): Pick<LocalMixShelf, "kind" | "parts"> {
  return { kind, parts };
}

describe("mixTitle", () => {
  it("words each kind that has no parts", () => {
    expect(mixTitle(mix("recent"))).toBe("Recently added");
    expect(mixTitle(mix("on_repeat"))).toBe("On repeat");
    expect(mixTitle(mix("rediscover"))).toBe("Rediscover");
    expect(mixTitle(mix("never_played"))).toBe("Never played");
  });

  it("puts the genre as the files spell it into the title", () => {
    expect(mixTitle(mix("genre", { genre: "Drum & Bass" }))).toBe("Drum & Bass mix");
  });

  it("words a decade without a group separator", () => {
    expect(mixTitle(mix("decade", { decade: 1990 }))).toBe("The 1990s");
    expect(mixTitle(mix("decade", { decade: 2010 }))).toBe("The 2010s");
  });

  it("names an artist's mix, and falls back to the generic line for an artist with no mix", () => {
    const artist = { ref: "local:band1", name: "Band" } as const;
    expect(mixTitle(mix("artist", { artist }))).toBe("More from Band");
    expect(mixTitle(mix("artist", { artist: { ...artist, name: "" } }))).toBe("More from this artist");
    expect(mixTitle(mix("artist"))).toBe("More from this artist");
  });
});
