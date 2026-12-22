// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { LocalMixShelf as MixDto } from "../api";
import type { ArtRef } from "../refs";
import LocalMixShelf from "./LocalMixShelf.svelte";

/// The covers' colours as the backend would answer them; a test sets them per cover.
const tints = vi.hoisted(() => ({ coverTint: vi.fn() }));

vi.mock("../coverTint", async (original) => ({
  ...(await original<typeof import("../coverTint")>()),
  coverTint: tints.coverTint,
}));

afterEach(() => {
  cleanup();
  tints.coverTint.mockReset();
});
tints.coverTint.mockResolvedValue(null);

const ART = (n: number) => `tidal:11111111-2222-3333-4444-55555555555${n}` as ArtRef;

function mix(patch: Partial<MixDto>): MixDto {
  return { id: "recent", kind: "recent", parts: {}, track_count: 42, covers: [], artists: [], ...patch };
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
        "Band Mix",
      ],
    ];
    for (const [shelf, title] of cases) {
      const { unmount } = show(shelf);
      expect(screen.getByRole("group", { name: title }), title).toBeTruthy();
      expect(screen.getByText(title)).toBeTruthy();
      unmount();
    }
  });

  it("names the artists most of the mix is by", () => {
    show(mix({ artists: ["Nirvana", "Metallica", "Danzig"] }));
    expect(screen.getByText("Nirvana, Metallica, Danzig")).toBeTruthy();
    expect(screen.queryByText("42 tracks")).toBeNull();
  });

  it("says how many tracks it plays, as a plural, when no artist is known", () => {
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

describe("the mix card's hover tint", () => {
  const BLUE = "#3d7bd9";
  const ORANGE = "#e08a2e";
  const card = () => screen.getByRole("group", { name: "Recently added" });
  const tintOf = () => card().style.getPropertyValue("--card-tint");
  const answer = (colors: (string | null)[]) =>
    tints.coverTint.mockImplementation(async (art: ArtRef) => colors[Number(art.slice(-1)) - 1] ?? null);
  const four = [ART(1), ART(2), ART(3), ART(4)];

  it("is the covers' most common colour, asked urgently on hover", async () => {
    answer([ORANGE, BLUE, BLUE, ORANGE]);
    show(mix({ covers: [...four, ART(5)] }));
    // The accent until a tint is known: nothing is set on the card.
    expect(tintOf()).toBe("");
    await fireEvent.pointerEnter(card());
    await vi.waitFor(() => expect(tintOf()).toBe(ORANGE));
    expect(tints.coverTint.mock.calls.map((call) => call[0])).toEqual(four);
    expect(tints.coverTint.mock.calls[0][2]).toEqual({ urgent: true, local: true });
    // Known for these covers: another hover does not ask again.
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint).toHaveBeenCalledTimes(4);
  });

  it("waits for every cover, and keeps the accent when none can be read", async () => {
    let release: (color: string) => void = () => {};
    tints.coverTint.mockImplementation((art: ArtRef) =>
      art === ART(1) ? new Promise<string>((resolve) => (release = resolve)) : Promise.resolve(BLUE),
    );
    show(mix({ covers: [ART(1), ART(2)] }));
    await fireEvent.focusIn(card());
    await Promise.resolve();
    expect(tintOf()).toBe("");
    release(ORANGE);
    await vi.waitFor(() => expect(tintOf()).toBe(ORANGE));
    cleanup();

    tints.coverTint.mockReset();
    tints.coverTint.mockResolvedValue(null);
    show(mix({ covers: [ART(1), ART(2)] }));
    await fireEvent.pointerEnter(card());
    await vi.waitFor(() => expect(tints.coverTint).toHaveBeenCalledTimes(2));
    await Promise.resolve();
    expect(tintOf()).toBe("");
    // A cover that could not be read is asked again on the next hover.
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint).toHaveBeenCalledTimes(4);
  });

  it("is prefetched when the card scrolls into view, and follows new covers", async () => {
    const seen: (() => void)[] = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(private notify: (entries: { isIntersecting: boolean }[]) => void) {}
        observe() {
          seen.push(() => this.notify([{ isIntersecting: true }]));
        }
        disconnect() {}
      },
    );
    try {
      answer([BLUE, ORANGE]);
      const { rerender } = show(mix({ covers: [ART(1)] }));
      expect(tints.coverTint).not.toHaveBeenCalled();
      seen.forEach((enter) => enter());
      await vi.waitFor(() => expect(tintOf()).toBe(BLUE));
      expect(tints.coverTint.mock.calls[0][2]).toEqual({ urgent: false, local: true });
      await rerender({ shelf: mix({ covers: [ART(2)] }) });
      await vi.waitFor(() => expect(tintOf()).toBe(ORANGE));
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("is the band's own colour on a flow mix, which asks for none", async () => {
    show(mix({ kind: "flow", id: "flow:calm", parts: { band: "calm" }, covers: four }));
    const flow = screen.getByRole("group", { name: "Calm flow" });
    await fireEvent.pointerEnter(flow);
    expect(tints.coverTint).not.toHaveBeenCalled();
    expect(flow.classList.contains("calm")).toBe(true);
  });

  it("asks nothing for a mix without covers", async () => {
    show(mix({ covers: [] }));
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint).not.toHaveBeenCalled();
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
