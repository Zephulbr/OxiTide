// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { cardRowFromPageItem, type CardRow } from "../cardRows";
import MediaCard from "./MediaCard.svelte";

const tints = vi.hoisted(() => ({ coverTint: vi.fn() }));
vi.mock("../coverTint", async (original) => ({
  ...(await original<typeof import("../coverTint")>()),
  coverTint: tints.coverTint,
}));

beforeEach(() => {
  tints.coverTint.mockReset();
  tints.coverTint.mockResolvedValue("#336699");
});
afterEach(cleanup);

const base = cardRowFromPageItem({
  id: "7",
  title: "Kind of Blue",
  item_type: "ALBUM",
  artwork: "11111111-2222-3333-4444-555555555555",
});
const local = (art: `local:${string}`): CardRow => ({ ...base, art });

const card = () => document.querySelector(".media") as HTMLElement;

describe("MediaCard's cover tint", () => {
  it("asks for a local cover's colour, and takes it on hover", async () => {
    render(MediaCard, { card: local("local:aaa"), variant: "tile", onclick: vi.fn() });
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint.mock.calls[0][0]).toBe("local:aaa");
    expect(tints.coverTint.mock.calls[0][2]).toEqual({ urgent: true, local: true });
    await vi.waitFor(() => expect(card().style.getPropertyValue("--card-tint")).toBe("#336699"));
    // The answer is kept: the next hover asks nothing.
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint).toHaveBeenCalledTimes(1);
  });

  it("asks again when a local card's cover changes", async () => {
    const view = render(MediaCard, { card: local("local:aaa"), variant: "tile", onclick: vi.fn() });
    await fireEvent.pointerEnter(card());
    await vi.waitFor(() => expect(card().style.getPropertyValue("--card-tint")).toBe("#336699"));
    tints.coverTint.mockResolvedValue("#993333");
    await view.rerender({ card: local("local:bbb") });
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint.mock.calls[1][0]).toBe("local:bbb");
    await vi.waitFor(() => expect(card().style.getPropertyValue("--card-tint")).toBe("#993333"));
  });

  it("asks for a TIDAL cover as before, without the local option", async () => {
    render(MediaCard, { card: base, variant: "tile", onclick: vi.fn() });
    expect(screen.getByText("Kind of Blue")).toBeTruthy();
    await fireEvent.pointerEnter(card());
    expect(tints.coverTint.mock.calls[0][0]).toBe("tidal:11111111-2222-3333-4444-555555555555");
    expect(tints.coverTint.mock.calls[0][2]).toEqual({ urgent: true });
  });
});
