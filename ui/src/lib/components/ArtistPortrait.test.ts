// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/svelte";
import ArtistPortrait from "./ArtistPortrait.svelte";

afterEach(cleanup);

const PICTURE = "tidal:c51ea121-e04a-4d36-b9b5-dd969f71cd3c";
const PICTURE_PATH = "https://resources.tidal.com/images/c51ea121/e04a/4d36/b9b5/dd969f71cd3c";

function sources(container: HTMLElement) {
  return [...container.querySelectorAll("img")].map((img) => img.getAttribute("src"));
}

describe("ArtistPortrait", () => {
  /// Older artist pictures have no 80px file and newer ones no 480 (artwork.ts),
  /// so the Artists index's small rows ask for 160.
  it("asks for a picture at a size every artist picture has", () => {
    const small = render(ArtistPortrait, { picture: PICTURE, name: "Overrated", size: 80 });
    expect(sources(small.container)).toEqual([`${PICTURE_PATH}/160x160.jpg`]);
    cleanup();

    const panel = render(ArtistPortrait, { picture: PICTURE, name: "Overrated" });
    expect(sources(panel.container)).toEqual([`${PICTURE_PATH}/320x320.jpg`]);
  });

  /// A collage is album covers, which have every size: the rows' covers stay at 80.
  it("leaves a collage's album covers at half the size", () => {
    const covers = ["tidal:a-1", "tidal:b-2", "tidal:c-3", "tidal:d-4"] as const;
    const { container } = render(ArtistPortrait, { picture: null, covers, name: "Overrated", size: 80 });
    expect(sources(container)).toEqual([
      "https://resources.tidal.com/images/a/1/80x80.jpg",
      "https://resources.tidal.com/images/b/2/80x80.jpg",
      "https://resources.tidal.com/images/c/3/80x80.jpg",
      "https://resources.tidal.com/images/d/4/80x80.jpg",
    ]);
  });

  it("shows the initial without a picture or covers", () => {
    const { container } = render(ArtistPortrait, { picture: null, name: "The Overrated", size: 80 });
    expect(sources(container)).toEqual([]);
    expect(container.querySelector(".initial")?.textContent).toBe("O");
  });
});
