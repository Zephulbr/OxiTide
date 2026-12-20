// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/svelte";
import type { ArtistProfile } from "../api";
import ArtistHero from "./ArtistHero.svelte";

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  const api = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "analyzeCover")
          return async () => ({ primary: "#ddaa88", secondary: "#332211", tertiary: "#221100" });
        return async () => undefined;
      },
    },
  );
  return { ...actual, api };
});

afterEach(cleanup);

function hero(profile: ArtistProfile | null, stats?: string) {
  return render(ArtistHero, {
    artist: { name: "Overrated", picture: null, cover_fallback: null },
    profile,
    stats,
    onPlay: () => {},
    onShuffle: () => {},
    onOpenLink: () => {},
  });
}

const profile = (counts: Partial<ArtistProfile>): ArtistProfile => ({ externalLinks: [], ...counts });

/// The text of each count line, and of each line's number.
function counts(container: HTMLElement) {
  const lines = [...container.querySelectorAll(".counts .stats")];
  return {
    lines: lines.map((line) => line.textContent),
    numbers: lines.map((line) => line.querySelector(".count")?.textContent),
  };
}

describe("ArtistHero counts", () => {
  it("stacks fans over listeners, each number in its own (accent) span", () => {
    const { container } = hero(profile({ numberOfFollowers: 346, listeners: 877 }));
    expect(counts(container)).toEqual({ lines: ["346 fans", "877 listeners"], numbers: ["346", "877"] });
  });

  it("drops the listeners line when TIDAL sent none, or 0", () => {
    for (const listeners of [null, undefined, 0]) {
      const { container } = hero(profile({ numberOfFollowers: 346, listeners }));
      expect(counts(container).lines).toEqual(["346 fans"]);
      cleanup();
    }
  });

  it("shows listeners alone when the profile has no follower count", () => {
    const { container } = hero(profile({ numberOfFollowers: null, listeners: 877 }));
    expect(counts(container).lines).toEqual(["877 listeners"]);
  });

  it("uses plural forms and compact numbers", () => {
    const { container } = hero(profile({ numberOfFollowers: 1, listeners: 1_106_540 }));
    expect(counts(container)).toEqual({ lines: ["1 fan", "1.1M listeners"], numbers: ["1", "1.1M"] });
  });

  it("keeps a Local artist's stats line when there are no counts", () => {
    const { container } = hero(null, "2 albums");
    expect(container.querySelector(".counts")).toBeNull();
    expect(container.querySelector(".name-row .stats")?.textContent).toBe("2 albums");
  });
});
