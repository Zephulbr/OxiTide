// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { GenreHit } from "../api";
import { t } from "../i18n.svelte";
import type { TrackView } from "../trackView.svelte";
import GenreTagFilter from "./GenreTagFilter.svelte";

afterEach(cleanup);

const hit = (name: string, tracks: number): GenreHit => ({ name, tracks, albums: 1 });
const ALL = [hit("Hard Rock", 226), hit("Metal", 105), hit("Pop", 247), hit("Rock", 306)];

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
    input,
    setFilter,
    onTags,
    load,
    async type(text: string) {
      await fireEvent.input(input, { target: { value: text } });
      await page.rerender({ view: view(text) });
    },
    retag: (next: string[]) => page.rerender({ tags: next, view: view("") }),
  };
}

const offered = () => screen.queryAllByRole("option").map((option) => option.textContent?.replace(/\s+/g, " ").trim());

describe("GenreTagFilter", () => {
  it("filters by the words typed, and offers the genres they name", async () => {
    const { type, setFilter, input } = await setup();
    expect(offered()).toEqual([]);
    await type("ro");
    expect(setFilter).toHaveBeenLastCalledWith("ro");
    expect(offered()).toEqual([`Rock ${t("common.trackCount", { count: 306 })}`, `Hard Rock ${t("common.trackCount", { count: 226 })}`]);
    expect(input.getAttribute("aria-expanded")).toBe("true");
    await type("night");
    expect(offered()).toEqual([]);
    expect(input.getAttribute("aria-expanded")).toBe("false");
  });

  it("makes a tag of the first genre on Enter and clears the words, or of the one the arrows reach", async () => {
    const { type, input, onTags, setFilter } = await setup(["Pop"]);
    await type("rock");
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(onTags).toHaveBeenLastCalledWith(["Pop", "Rock"]);
    expect(setFilter).toHaveBeenLastCalledWith("");
    expect(offered()).toEqual([]);

    await type("rock");
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(document.getElementById(input.getAttribute("aria-activedescendant") ?? "")?.textContent).toContain("Hard Rock");
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(onTags).toHaveBeenLastCalledWith(["Pop", "Hard Rock"]);
  });

  it("takes a clicked genre, and closes on Escape and when the field is left", async () => {
    const { type, input, onTags } = await setup();
    await type("met");
    await fireEvent.click(screen.getByRole("option", { name: /Metal/ }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    await type("met");
    await fireEvent.keyDown(input, { key: "Escape" });
    expect(offered()).toEqual([]);
    await type("meta");
    expect(offered()).toHaveLength(1);
    await fireEvent.blur(input);
    expect(offered()).toEqual([]);
  });

  it("removes a tag by its button, and the last one with Backspace in the empty field only", async () => {
    const { type, input, onTags } = await setup(["Rock", "Metal"]);
    const tags = screen.getByRole("list");
    expect(within(tags).getAllByRole("listitem").map((tag) => tag.textContent?.trim())).toEqual(["Rock", "Metal"]);
    await fireEvent.click(within(tags).getByRole("button", { name: t("filter.removeGenre", { genre: "Rock" }) }));
    expect(onTags).toHaveBeenLastCalledWith(["Metal"]);
    await fireEvent.keyDown(input, { key: "Backspace" });
    expect(onTags).toHaveBeenLastCalledWith(["Rock"]);
    onTags.mockClear();
    await type("a");
    await fireEvent.keyDown(input, { key: "Backspace" });
    expect(onTags).not.toHaveBeenCalled();
  });

  it("asks again what goes with the tags when they change", async () => {
    const { load, retag, type } = await setup();
    expect(load).toHaveBeenLastCalledWith([]);
    await retag(["Rock"]);
    await waitFor(() => expect(load).toHaveBeenLastCalledWith(["Rock"]));
    await type("rock");
    await waitFor(() => expect(offered()).toEqual([`Hard Rock ${t("common.trackCount", { count: 226 })}`]));
  });
});
