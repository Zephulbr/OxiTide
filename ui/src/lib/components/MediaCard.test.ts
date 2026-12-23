// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import type { PageItem } from "../api";
import type { CardActions } from "../cardActions";
import { cardRowFromPageItem, type CardRow } from "../cardRows";
import MediaCard from "./MediaCard.svelte";

const fake = vi.hoisted(() => ({ actions: undefined as CardActions | undefined }));

vi.mock("../api", () => ({
  api: { analyzeCover: vi.fn(async () => ({ primary: "#111", secondary: "#222", tertiary: "#333" })) },
  trackToQueueItem: vi.fn(),
}));

vi.mock("../cardActions", async (importOriginal) => {
  const original = await importOriginal<typeof import("../cardActions")>();
  return { ...original, getCardActions: () => fake.actions };
});

afterEach(() => {
  cleanup();
  fake.actions = undefined;
});

function actions(): CardActions {
  return { play: vi.fn(async () => {}), openArtist: vi.fn(), menu: vi.fn(() => []) };
}

const album: PageItem = {
  id: "7",
  title: "Evangelion Finally",
  item_type: "ALBUM",
  artwork: null,
  artist_refs: [{ id: 3, name: "Arianne" }],
};

describe("MediaCard drag", () => {
  function pointer(type: string, target: EventTarget, x: number, y: number) {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0 });
    Object.defineProperty(event, "pointerType", { value: "mouse" });
    target.dispatchEvent(event);
  }

  it("carries the card's collection, and the drag never opens it", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    const { dragDrop } = await import("../dragDrop.svelte");
    fake.actions = actions();
    const open = vi.fn();
    render(MediaCard, { card: cardRowFromPageItem(album), variant: "carousel", onclick: open });
    const cover = screen.getByRole("button", { name: "Open Evangelion Finally" });

    pointer("pointerdown", cover, 0, 0);
    pointer("pointermove", window, 40, 40);
    expect(dragDrop.active).toEqual({
      kind: "collection",
      target: { kind: "album", id: "tidal:7", title: "Evangelion Finally" },
      cover: null,
    });
    pointer("pointerup", window, 40, 40);
    cover.click();
    expect(open).not.toHaveBeenCalled();

    vi.runAllTimers();
    cover.click();
    expect(open).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });

  it("carries nothing from an artist card", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    const { dragDrop } = await import("../dragDrop.svelte");
    const artist: PageItem = { id: "3", title: "Arianne", item_type: "ARTIST", artwork: null };
    render(MediaCard, { card: cardRowFromPageItem(artist), variant: "tile", onclick: vi.fn() });
    pointer("pointerdown", screen.getByRole("button"), 0, 0);
    pointer("pointermove", window, 40, 40);
    expect(dragDrop.active).toBeNull();
    pointer("pointerup", window, 40, 40);
    vi.runAllTimers();
    vi.useRealTimers();
  });
});

describe("MediaCard collection cards", () => {
  it("splits into open, play, title and artist targets", async () => {
    const a = actions();
    fake.actions = a;
    const open = vi.fn();
    render(MediaCard, { card: cardRowFromPageItem(album), variant: "carousel", onclick: open });

    await fireEvent.click(screen.getByRole("button", { name: "Open Evangelion Finally" }));
    expect(open).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByText("Evangelion Finally"));
    expect(open).toHaveBeenCalledTimes(2);

    await fireEvent.click(screen.getByRole("link", { name: "Arianne" }));
    expect(a.openArtist).toHaveBeenCalledWith("tidal:3");

    await fireEvent.click(screen.getByRole("button", { name: "Play Evangelion Finally" }));
    expect(a.play).toHaveBeenCalledWith({ kind: "album", id: "tidal:7", title: "Evangelion Finally" });
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("opens the context menu with the card's items", async () => {
    const a = actions();
    fake.actions = a;
    render(MediaCard, { card: cardRowFromPageItem(album), variant: "tile", onclick: vi.fn() });
    await fireEvent.contextMenu(screen.getByRole("group", { name: "Evangelion Finally" }));
    expect(a.menu).toHaveBeenCalledWith(cardRowFromPageItem(album), {
      kind: "album",
      id: "tidal:7",
      title: "Evangelion Finally",
    });
  });

  it("stays a single button without a provider, for tracks, and for action cards", () => {
    render(MediaCard, { card: cardRowFromPageItem(album), variant: "tile", onclick: vi.fn() });
    expect(screen.queryByRole("group")).toBeNull();
    cleanup();

    fake.actions = actions();
    render(MediaCard, {
      card: cardRowFromPageItem({ id: "9", title: "Song", item_type: "TRACK" }),
      variant: "tile",
      onclick: vi.fn(),
    });
    expect(screen.queryByRole("group")).toBeNull();
    cleanup();

    render(MediaCard, {
      card: cardRowFromPageItem({ id: "artist-1", title: "A Radio", item_type: "MIX_LIST" }),
      variant: "row",
      playButton: true,
      onclick: vi.fn(),
    });
    expect(screen.queryByRole("group")).toBeNull();
  });
});

describe("MediaCard release types", () => {
  const show = (item: Partial<PageItem>) => {
    const { container } = render(MediaCard, {
      card: cardRowFromPageItem({ ...album, ...item }),
      variant: "tile",
      onclick: vi.fn(),
    });
    const card = container.querySelector(".media");
    const line = container.querySelector(".sub")?.textContent ?? null;
    cleanup();
    return { square: card?.classList.contains("record"), line };
  };

  it("names a single before its artists and keeps its rounded corners", () => {
    fake.actions = actions();
    expect(show({ release_type: "SINGLE" })).toEqual({ square: false, line: "Single · Arianne" });
  });

  it("names a single before a plain subtitle, or on its own", () => {
    for (const provided of [actions(), undefined]) {
      fake.actions = provided;
      expect(show({ release_type: "SINGLE", artist_refs: [], subtitle: "2023" }).line).toBe("Single · 2023");
      expect(show({ release_type: "SINGLE", artist_refs: [] }).line).toBe("Single");
    }
  });

  it("draws albums and EPs square, with no label", () => {
    fake.actions = actions();
    expect(show({ release_type: "EP" })).toEqual({ square: true, line: "Arianne" });
    expect(show({ release_type: "ALBUM" })).toEqual({ square: true, line: "Arianne" });
    expect(show({})).toEqual({ square: false, line: "Arianne" });
  });
});

describe("MediaCard from another source's row", () => {
  /// A local album as its source states it: refs and names, no TIDAL id.
  const localAlbum: CardRow = {
    shape: "album",
    title: "Local LP",
    subtitle: null,
    art: null,
    artists: [{ ref: "local:artist-1", name: "Local artist" }],
    record: false,
    single: false,
    id: "local:album-1",
    route: { name: "album", id: "local:album-1" },
    target: { kind: "album", id: "local:album-1", title: "Local LP" },
    track: null,
  };

  it("opens its album, links its artist and offers its menu by ref", async () => {
    const a = actions();
    fake.actions = a;
    const open = vi.fn();
    render(MediaCard, { card: localAlbum, variant: "carousel", onclick: open });

    await fireEvent.click(screen.getByRole("link", { name: "Local artist" }));
    expect(a.openArtist).toHaveBeenCalledWith("local:artist-1");

    await fireEvent.click(screen.getByRole("button", { name: "Play Local LP" }));
    expect(a.play).toHaveBeenCalledWith({ kind: "album", id: "local:album-1", title: "Local LP" });

    await fireEvent.contextMenu(screen.getByRole("group", { name: "Local LP" }));
    expect(a.menu).toHaveBeenCalledWith(localAlbum, { kind: "album", id: "local:album-1", title: "Local LP" });
  });
});
