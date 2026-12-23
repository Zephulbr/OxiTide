// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, createEvent, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { GenreHit } from "../api";
import { t } from "../i18n.svelte";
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

const hit = (name: string, tracks: number, albums = 1): GenreHit => ({ name, tracks, albums });
const ALL = [hit("Folk Rock", 41), hit("Hard Rock", 226), hit("Metal", 105), hit("Pop", 247), hit("Punk Rock", 73), hit("Rock", 306)];
const HINT = "Filter tracks";

/// The field on a page that takes its words and tags.
async function setup({ tags = [], value = "", genres = ALL, focus = true, ...props }: { tags?: string[]; value?: string; genres?: GenreHit[]; focus?: boolean; count?: (genre: GenreHit) => number } = {}) {
  const onText = vi.fn((text: string) => page.rerender({ value: text }));
  const onTags = vi.fn((next: string[]) => page.rerender({ tags: next }));
  const load = vi.fn(async (within: readonly string[]) => genres.filter((genre) => !within.includes(genre.name)));
  const page = render(GenreTagFilter, { value, tags, onText, onTags, load, placeholder: HINT, ...props });
  await waitFor(() => expect(load).toHaveBeenCalled());
  const input = screen.getByRole("combobox", { name: HINT }) as HTMLInputElement;
  if (focus) {
    input.focus();
    await waitFor(() => expect(input.getAttribute("aria-expanded")).toBe(genres.length > tags.length ? "true" : "false"));
  }
  return {
    page,
    input,
    onText,
    onTags,
    load,
    type: (text: string) => fireEvent.input(input, { target: { value: text } }),
    /// Presses a key; true when the field took it, so the browser does nothing more with it.
    async press(key: string, more: object = {}) {
      const event = createEvent.keyDown(input, { key, ...more });
      await fireEvent(input, event);
      return event.defaultPrevented;
    },
    /// The lighter text in the field.
    ending: () => text(page.container.querySelector(".ending")),
    more: () => page.container.querySelector<HTMLButtonElement>("button.all")!,
  };
}

const text = (node: Element | null) => node?.textContent?.replace(/\s+/g, " ").trim();
const offered = () => screen.queryAllByRole("option").map(text);
const lit = () => text(screen.queryByRole("option", { selected: true }));

describe("GenreTagFilter", () => {
  it("opens its lip on focus with the largest genres, none of them lit, so Tab passes through", async () => {
    const { input, press, ending, onTags } = await setup({ focus: false });
    expect(offered()).toEqual([]);
    expect(input.placeholder).toBe(HINT);
    input.focus();
    await waitFor(() => expect(offered().slice(0, 3)).toEqual(["Rock 306", "Pop 247", "Hard Rock 226"]));
    expect(lit()).toBeUndefined();
    expect(ending()).toBeUndefined();
    expect(await press("Tab")).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
  });

  it("filters by the words typed and offers the genres they name, the lit one finished in the field", async () => {
    const { type, onText, ending } = await setup();
    await type("ro");
    expect(onText).toHaveBeenLastCalledWith("ro");
    expect(offered()).toEqual(["Rock 306 Tab", "Hard Rock 226", "Punk Rock 73", "Folk Rock 41"]);
    expect(ending()).toBe("rock");
  });

  it("is a plain filter for words that name no genre: no lip, and the keys do nothing of their own", async () => {
    const { type, press, onText, input, ending } = await setup();
    await type("metallica");
    expect(onText).toHaveBeenLastCalledWith("metallica");
    expect(offered()).toEqual([]);
    expect(input.getAttribute("aria-expanded")).toBe("false");
    expect(ending()).toBeUndefined();
    for (const key of ["Tab", "Enter", "ArrowDown", "ArrowRight", "Escape"]) expect(await press(key)).toBe(false);
    expect(input.value).toBe("metallica");
    // A letter less, and there is one again.
    await type("metal");
    expect(offered()).toEqual(["Metal 105 Tab"]);
  });

  it("writes the whole name after the text where the text is a word further in, and in the empty field", async () => {
    const { type, press, ending, input } = await setup();
    await type("rock");
    // The name is all there: nothing to finish.
    expect(ending()).toBeUndefined();
    await press("ArrowDown");
    expect(ending()).toBe("rock Hard Rock");
    await type("");
    expect(ending()).toBeUndefined();
    await press("ArrowDown");
    expect(ending()).toBe("Rock");
    expect(input.placeholder).toBe("");
    expect(screen.getByRole("combobox", { name: HINT })).toBe(input);
  });

  it("makes a tag of the lit genre on Tab, clears the words and stays open for the next", async () => {
    const { type, press, onTags, onText } = await setup({ tags: ["Pop"] });
    await type("rock");
    expect(await press("Tab", { shiftKey: true })).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
    expect(await press("Tab")).toBe(true);
    expect(onTags).toHaveBeenLastCalledWith(["Pop", "Rock"]);
    expect(onText).toHaveBeenLastCalledWith("");
    await waitFor(() => expect(offered()[0]).toBe("Hard Rock 226"));
    expect(await press("Tab")).toBe(false);
  });

  it("walks every genre with the arrows, round the end, and slides the lit one into view", async () => {
    const { type, press, input, onTags, page } = await setup();
    const count = () => text(page.container.querySelector(".more"));
    expect(count()).toBe("6");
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
    expect(count()).toBe("4/4");
    expect(lit()).toContain("Folk Rock");
    await press("ArrowDown");
    expect(lit()).toContain("Rock 306");
    await press("Tab");
    expect(onTags).toHaveBeenLastCalledWith(["Rock"]);
  });

  it("leaves left and right to the text while the caret is in it, and left at the first genre", async () => {
    const { type, press, input } = await setup();
    await type("rock");
    expect(await press("ArrowLeft")).toBe(false);
    input.setSelectionRange(1, 1);
    expect(await press("ArrowRight")).toBe(false);
    expect(lit()).toContain("Rock 306");
  });

  it("opens every genre as a panel from its arrow, and keeps it open for more than one", async () => {
    const { more, page, ending, press, onTags } = await setup();
    const panel = () => page.container.querySelector(".grid");
    await fireEvent.click(more());
    expect(panel()?.querySelectorAll("[role=option]")).toHaveLength(6);
    // Asked for, so the first is lit; what Tab adds stands in the field and nowhere in the list.
    expect(ending()).toBe("Rock");
    expect(lit()).toBe("Rock 306");
    await press("Tab");
    expect(onTags).toHaveBeenLastCalledWith(["Rock"]);
    await waitFor(() => expect(panel()?.querySelectorAll("[role=option]")).toHaveLength(5));
    expect(ending()).toBe("Pop");
    await fireEvent.click(more());
    expect(panel()).toBeNull();
    expect(lit()).toBeUndefined();
  });

  it("has no arrow for the few genres a row holds", async () => {
    const { type, more } = await setup();
    expect(more().classList.contains("idle")).toBe(false);
    await type("po");
    expect(offered()).toEqual(["Pop 247 Tab"]);
    expect(more().classList.contains("idle")).toBe(true);
  });

  it("keeps the words on Enter and Escape and closes, until a letter, an arrow down or a click", async () => {
    const { type, press, input, onText, onTags } = await setup();
    await type("met");
    onText.mockClear();
    expect(await press("Enter")).toBe(true);
    expect(offered()).toEqual([]);
    expect(input.value).toBe("met");
    expect(await press("Tab")).toBe(false);
    await press("ArrowDown");
    expect(offered()).toEqual(["Metal 105"]);
    await press("Escape");
    expect(offered()).toEqual([]);
    await fireEvent.click(input);
    expect(offered()).toHaveLength(1);
    await press("Escape");
    await type("meta");
    expect(offered()).toEqual(["Metal 105 Tab"]);
    expect(onText).toHaveBeenCalledTimes(1);
    expect(onTags).not.toHaveBeenCalled();
  });

  it("takes a clicked genre, and closes when the field is left: Tab passes a field with words in it", async () => {
    const { type, press, input, onTags } = await setup();
    await type("met");
    await fireEvent.click(screen.getByRole("option", { name: /Metal/ }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    onTags.mockClear();
    await type("ro");
    await fireEvent.blur(input);
    expect(offered()).toEqual([]);
    await fireEvent.focus(input);
    expect(offered()).toHaveLength(4);
    expect(await press("Tab")).toBe(false);
    expect(onTags).not.toHaveBeenCalled();
  });

  it("removes a tag by its button, and the last one with Backspace in the empty field only", async () => {
    const { type, press, onTags } = await setup({ tags: ["Rock", "Metal", "Pop"] });
    const tags = screen.getByRole("list");
    expect(within(tags).getAllByRole("listitem").map(text)).toEqual(["Rock", "Metal", "Pop"]);
    await fireEvent.click(within(tags).getByRole("button", { name: t("filter.removeGenre", { genre: "Rock" }) }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal", "Pop"]);
    await press("Backspace");
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    onTags.mockClear();
    await type("a");
    await press("Backspace");
    expect(onTags).not.toHaveBeenCalled();
  });

  it("clears the words by its button and keeps the tags", async () => {
    const { type, onText, onTags, input } = await setup({ tags: ["Pop"] });
    await type("night");
    await fireEvent.click(screen.getByRole("button", { name: t("filter.clear") }));
    expect(onText).toHaveBeenLastCalledWith("");
    expect(document.activeElement).toBe(input);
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

  it("orders and counts by what the page lists, and leaves out what it lists none of", async () => {
    const genres = [hit("Jazz", 90, 2), hit("Pop", 5, 7), hit("Polka", 9, 0)];
    await setup({ genres, count: (genre) => genre.albums });
    expect(offered()).toEqual(["Pop 7", "Jazz 2"]);
  });

  it("stays shut for a library without genres", async () => {
    const { type } = await setup({ genres: [] });
    await type("rock");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("asks again what goes with the tags when they or the library change", async () => {
    const { load, page } = await setup();
    expect(load).toHaveBeenLastCalledWith([]);
    await page.rerender({ tags: ["Rock"] });
    await waitFor(() => expect(load).toHaveBeenLastCalledWith(["Rock"]));
    expect(load).toHaveBeenCalledTimes(2);
    await page.rerender({ revision: 1 });
    await waitFor(() => expect(load).toHaveBeenCalledTimes(3));
  });
});
