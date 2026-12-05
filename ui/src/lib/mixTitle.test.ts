import { describe, expect, it } from "vitest";
import type { LocalMixShelf } from "./api";
import { mixTitle } from "./mixTitle";
import { mixTitle as remoteMixTitle } from "../remote/mixTitle";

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

  it("names an artist's mix as TIDAL's is, and falls back to the generic line for an artist with no mix", () => {
    const artist = { ref: "local:band1", name: "Band" } as const;
    expect(mixTitle(mix("artist", { artist }))).toBe("Band Mix");
    expect(mixTitle(mix("artist", { artist: { ...artist, name: "" } }))).toBe("Artist mix");
    expect(mixTitle(mix("artist"))).toBe("Artist mix");
  });

  it("names a similar mix from its seed's title, and without one when the row could not be read", () => {
    const track = { ref: "local:t1", title: "Blue in Green", artist: "Band" } as const;
    expect(mixTitle(mix("similar", { track }))).toBe("Similar to Blue in Green");
    expect(mixTitle(mix("similar", { track: { ...track, title: "" } }))).toBe("Similar vibe");
    expect(mixTitle(mix("similar"))).toBe("Similar vibe");
  });

  it("gives each flow band its own title", () => {
    expect(mixTitle(mix("flow", { band: "calm" }))).toBe("Calm flow");
    expect(mixTitle(mix("flow", { band: "steady" }))).toBe("Steady flow");
    expect(mixTitle(mix("flow", { band: "lively" }))).toBe("Lively flow");
  });
});

describe("the phone's mixTitle", () => {
  it("words the same sound mixes from its own catalog", () => {
    const track = { ref: "local:t1", title: "Blue in Green", artist: "Band" } as const;
    expect(remoteMixTitle(mix("similar", { track }))).toBe("Similar to Blue in Green");
    expect(remoteMixTitle(mix("similar", { track: { ...track, title: "" } }))).toBe("Similar vibe");
    expect(remoteMixTitle(mix("flow", { band: "calm" }))).toBe("Calm flow");
    expect(remoteMixTitle(mix("flow", { band: "steady" }))).toBe("Steady flow");
    expect(remoteMixTitle(mix("flow", { band: "lively" }))).toBe("Lively flow");
  });

  it("names an artist's mix as the desktop does", () => {
    const artist = { ref: "local:band1", name: "Band" } as const;
    expect(remoteMixTitle(mix("artist", { artist }))).toBe("Band Mix");
  });
});
