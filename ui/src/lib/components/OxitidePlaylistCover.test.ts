// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import OxitidePlaylistCover from "./OxitidePlaylistCover.svelte";

vi.mock("../api", () => ({ api: {} }));

afterEach(cleanup);

const art = (n: number) => `tidal:00000000-0000-4000-8000-00000000000${n}`;

describe("OxitidePlaylistCover", () => {
  it("makes a 2×2 mosaic of four different covers, skipping repeats and gaps", () => {
    render(OxitidePlaylistCover, { arts: [art(1), art(1), null, art(2), undefined, art(3), art(4), art(5)], alt: "Road trip cover" });
    const mosaic = screen.getByRole("img", { name: "Road trip cover" });
    const covers = mosaic.querySelectorAll("img");
    expect(covers).toHaveLength(4);
    [...covers].forEach((img, at) => expect(img.getAttribute("src")).toContain(`00000000000${at + 1}`));
  });

  it("shows the first cover whole when fewer than four differ", () => {
    render(OxitidePlaylistCover, { arts: [art(1), art(2), art(1)], alt: "Cover" });
    const images = screen.getAllByRole("img");
    expect(images).toHaveLength(1);
    expect(images[0].getAttribute("src")).toContain("000000000001");
  });

  it("shows the cover fallback for a playlist with no art", () => {
    render(OxitidePlaylistCover, { arts: [null, undefined], alt: "Empty" });
    expect(screen.getByRole("img", { name: "Empty" })).toBeTruthy();
    expect(document.querySelectorAll("img")).toHaveLength(0);
  });
});
