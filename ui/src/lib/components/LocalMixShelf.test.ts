// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { LocalMixShelf as MixDto } from "../api";
import type { ArtRef } from "../refs";
import LocalMixShelf from "./LocalMixShelf.svelte";

afterEach(cleanup);

const ART = (n: number) => `tidal:11111111-2222-3333-4444-55555555555${n}` as ArtRef;

function mix(patch: Partial<MixDto>): MixDto {
  return { id: "recent", kind: "recent", parts: {}, track_count: 42, covers: [], ...patch };
}

function show(shelf: MixDto) {
  const onopen = vi.fn();
  const onplay = vi.fn();
  const view = render(LocalMixShelf, { shelf, onopen, onplay });
  return { onopen, onplay, ...view };
}

describe("the mix card's title", () => {
  it("is worded from the kind and its parts, one whole message each", () => {
    const cases: [MixDto, string][] = [
      [mix({ kind: "recent" }), "Recently added"],
      [mix({ kind: "on_repeat", id: "on_repeat" }), "On repeat"],
      [mix({ kind: "rediscover", id: "rediscover" }), "Rediscover"],
      [mix({ kind: "never_played", id: "never_played" }), "Never played"],
      [mix({ kind: "genre", id: "genre:jazz", parts: { genre: "Jazz" } }), "Jazz mix"],
      [mix({ kind: "decade", id: "decade:1990", parts: { decade: 1990 } }), "The 1990s"],
      [
        mix({ kind: "artist", id: "artist:7", parts: { artist: { ref: "local:band1", name: "Band" } } }),
        "More from Band",
      ],
    ];
    for (const [shelf, title] of cases) {
      const { unmount } = show(shelf);
      expect(screen.getByRole("group", { name: title }), title).toBeTruthy();
      expect(screen.getByText(title)).toBeTruthy();
      unmount();
    }
  });

  it("says how many tracks the mix plays, as a plural", () => {
    show(mix({ track_count: 1 }));
    expect(screen.getByText("1 track")).toBeTruthy();
    cleanup();
    show(mix({ track_count: 100 }));
    expect(screen.getByText("100 tracks")).toBeTruthy();
  });
});

describe("the mix card's cover mosaic", () => {
  const cells = (container: HTMLElement) => container.querySelectorAll(".mosaic .cell");

  it("fills the card with one cover", () => {
    const { container } = show(mix({ covers: [ART(1)] }));
    expect(cells(container).length).toBe(1);
    expect(container.querySelector(".mosaic.n1")).toBeTruthy();
    expect(container.querySelectorAll(".mosaic img").length).toBe(1);
  });

  it("lays two, three and four covers out as 2, 3 and 4 cells", () => {
    for (const n of [2, 3, 4]) {
      const { container, unmount } = show(mix({ covers: Array.from({ length: n }, (_, i) => ART(i + 1)) }));
      expect(cells(container).length, `${n} covers`).toBe(n);
      expect(container.querySelector(`.mosaic.n${n}`), `${n} covers`).toBeTruthy();
      unmount();
    }
  });

  it("draws at most four covers", () => {
    const { container } = show(mix({ covers: [ART(1), ART(2), ART(3), ART(4), ART(5)] }));
    expect(cells(container).length).toBe(4);
  });

  it("uses the existing placeholder when there is no cover", () => {
    const { container } = show(mix({ covers: [] }));
    expect(cells(container).length).toBe(1);
    expect(container.querySelectorAll(".mosaic img").length).toBe(0);
    expect(container.querySelector(".mosaic .cover.fallback")).toBeTruthy();
  });
});

describe("the mix card's actions", () => {
  it("opens the mix from the cover and plays it from the play button", async () => {
    const { onopen, onplay } = show(mix({}));
    await fireEvent.click(screen.getByRole("button", { name: "Open Recently added" }));
    expect(onopen).toHaveBeenCalledTimes(1);
    expect(onplay).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Play Recently added" }));
    expect(onplay).toHaveBeenCalledTimes(1);
    expect(onopen).toHaveBeenCalledTimes(1);
  });
});
