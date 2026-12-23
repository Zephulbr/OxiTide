// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, createEvent, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { GenreHit } from "../api";
import { t } from "../i18n.svelte";
import type { TrackView } from "../trackView.svelte";
import GenreTagFilter from "./GenreTagFilter.svelte";

const slid = vi.fn();
beforeEach(() => {
  // jsdom has no layout to scroll.
  Element.prototype.scrollIntoView = function (this: Element) {
    slid(this.textContent);
  };
});
afterEach(() => {
  cleanup();
  slid.mockClear();
});

const hit = (name: string, tracks: number): GenreHit => ({ name, tracks, albums: 1 });
const ALL = [hit("Folk Rock", 41), hit("Hard Rock", 226), hit("Metal", 105), hit("Pop", 247), hit("Punk Rock", 73), hit("Rock", 306)];

/// The field over a stand-in view: the test rerenders it with what it set.
async function setup(tags: string[] = [], filter = "") {
  const setFilter = vi.fn();
  const onTags = vi.fn();
  const load = vi.fn(async (within: readonly string[]) => ALL.filter((genre) => !within.includes(genre.name)));
  const view = (text: string) => ({ filter: text, setFilter, preparing: false, error: "", retry: vi.fn() }) as unknown as TrackView;
  const page = render(GenreTagFilter, { view: view(filter), tags, load, onTags });
  await waitFor(() => expect(load).toHaveBeenCalled());
  const input = screen.getByRole("combobox") as HTMLInputElement;
  return {
    page,
    input,
    setFilter,
    onTags,
    load,
    async type(text: string) {
      await fireEvent.input(input, { target: { value: text } });
      await page.rerender({ view: view(text) });
    },
    /// Presses a key; true when the field took it, so the browser does nothing more with it.
    async press(key: string, more: object = {}) {
      const event = createEvent.keyDown(input, { key, ...more });
      await fireEvent(input, event);
      return event.defaultPrevented;
    },
    retag: (next: string[]) => page.rerender({ tags: next, view: view("") }),
  };
}

const text = (node: Element | null) => node?.textContent?.replace(/\s+/g, " ").trim();
const offered = () => screen.queryAllByRole("option").map(text);
const lit = () => text(screen.queryByRole("option", { selected: true }));

describe("GenreTagFilter", () => {
  it("filters by the words typed, and offers the genres they name in the field", async () => {
    const { type, setFilter, input, page } = await setup();
    expect(offered()).toEqual([]);
    await type("ro");
    expect(setFilter).toHaveBeenLastCalledWith("ro");
    expect(offered()).toEqual(["Rock 306 Tab", "Hard Rock 226", "Punk Rock 73", "Folk Rock 41"]);
    expect(input.getAttribute("aria-expanded")).toBe("true");
    expect(input.closest(".field")?.contains(screen.getByRole("listbox"))).toBe(true);
    // The rest of the lit genre's name stands after the text, where the name starts with it.
    expect(page.container.querySelector(".ending")?.lastChild?.textContent).toBe("ck");
    await type("night");
    expect(offered()).toEqual([]);
    expect(page.container.querySelector(".ending")).toBeNull();
    expect(input.getAttribute("aria-expanded")).toBe("false");
  });

  it("makes a tag of the lit genre on Tab and clears the words; with nothing offered Tab moves on", async () => {
    const { type, press, onTags, setFilter } = await setup(["Pop"]);
    expect(await press("Tab")).toBe(false);
    await type("rock");
    expect(await press("Tab", { shiftKey: true })).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
    expect(await press("Tab")).toBe(true);
    expect(onTags).toHaveBeenLastCalledWith(["Pop", "Rock"]);
    expect(setFilter).toHaveBeenLastCalledWith("");
    expect(offered()).toEqual([]);
    expect(await press("Tab")).toBe(false);
  });

  it("walks every genre with the arrows, round the end, and slides the lit one into view", async () => {
    const { type, press, input, onTags, page } = await setup();
    const count = () => text(page.container.querySelector(".more"));
    await type("rock");
    expect(count()).toBe("1/4");
    await press("ArrowDown");
    expect(lit()).toBe("Hard Rock 226 Tab");
    expect(text(document.getElementById(input.getAttribute("aria-activedescendant") ?? ""))).toBe("Hard Rock 226 Tab");
    await waitFor(() => expect(slid).toHaveBeenLastCalledWith(expect.stringContaining("Hard Rock")));
    await press("ArrowRight");
    expect(count()).toBe("3/4");
    await press("ArrowLeft");
    expect(lit()).toContain("Hard Rock");
    await press("ArrowUp");
    await press("ArrowUp");
    expect(lit()).toContain("Folk Rock");
    expect(count()).toBe("4/4");
    await press("ArrowDown");
    expect(lit()).toContain("Rock 306");
    // The mouse has the counter for it.
    await fireEvent.click(page.container.querySelector(".more")!);
    await press("Tab");
    expect(onTags).toHaveBeenLastCalledWith(["Hard Rock"]);
  });

  it("leaves left and right to the text while the caret is in it, and left at the first genre", async () => {
    const { type, press, input } = await setup();
    await type("rock");
    expect(await press("ArrowLeft")).toBe(false);
    input.setSelectionRange(1, 1);
    expect(await press("ArrowRight")).toBe(false);
    expect(lit()).toContain("Rock 306");
  });

  it("shows no counter for the few genres that fit", async () => {
    const { type, page } = await setup();
    await type("po");
    expect(offered()).toEqual(["Pop 247 Tab"]);
    expect(page.container.querySelector(".more")).toBeNull();
  });

  it("keeps the words on Enter and Escape and puts the genres away, until a letter or an arrow down", async () => {
    const { type, press, setFilter, onTags } = await setup();
    await type("met");
    setFilter.mockClear();
    expect(await press("Enter")).toBe(true);
    expect(offered()).toEqual([]);
    expect(await press("Tab")).toBe(false);
    await press("ArrowDown");
    expect(offered()).toEqual(["Metal 105 Tab"]);
    await press("Escape");
    expect(offered()).toEqual([]);
    await type("meta");
    expect(offered()).toHaveLength(1);
    expect(setFilter).toHaveBeenCalledTimes(1);
    expect(onTags).not.toHaveBeenCalled();
  });

  it("takes a clicked genre, and offers none once the field is left: Tab passes through it then", async () => {
    const { type, press, input, onTags } = await setup();
    await type("met");
    await fireEvent.click(screen.getByRole("option", { name: /Metal/ }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    onTags.mockClear();
    await type("met");
    await fireEvent.blur(input);
    expect(offered()).toEqual([]);
    await fireEvent.focus(input);
    expect(await press("Tab")).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
    await fireEvent.click(input);
    expect(offered()).toHaveLength(1);
  });

  it("removes a tag by its button, and the last one with Backspace in the empty field only", async () => {
    const { type, press, onTags } = await setup(["Rock", "Metal"]);
    const tags = screen.getByRole("list");
    expect(within(tags).getAllByRole("listitem").map(text)).toEqual(["Rock", "Metal"]);
    await fireEvent.click(within(tags).getByRole("button", { name: t("filter.removeGenre", { genre: "Rock" }) }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    await press("Backspace");
    expect(onTags).toHaveBeenLastCalledWith(["Rock"]);
    onTags.mockClear();
    await type("a");
    await press("Backspace");
    expect(onTags).not.toHaveBeenCalled();
  });

  it("leaves the keys to an input method that is composing", async () => {
    const { type, press, onTags } = await setup();
    await type("rock");
    expect(await press("Tab", { isComposing: true })).toBe(false);
    expect(await press("Enter", { isComposing: true })).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
    expect(offered()).toHaveLength(4);
  });

  it("asks again what goes with the tags when they change", async () => {
    const { load, retag, type } = await setup();
    expect(load).toHaveBeenLastCalledWith([]);
    await retag(["Rock"]);
    await waitFor(() => expect(load).toHaveBeenLastCalledWith(["Rock"]));
    await type("hard");
    await waitFor(() => expect(offered()).toEqual(["Hard Rock 226 Tab"]));
  });
});
