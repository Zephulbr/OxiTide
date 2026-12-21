// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import PictureTiles from "./PictureTiles.svelte";

afterEach(cleanup);

const options = [
  { value: "disc", label: "Disc", hint: "A turning record" },
  { value: "sleeve", label: "Sleeve" },
  { value: "none", label: "None" },
];
const picture = createRawSnippet((value: () => string) => ({
  render: () => `<i data-picture="${value()}">not read</i>`,
}));

function mount(value = "disc") {
  const onchange = vi.fn();
  render(PictureTiles, { value, options, label: "Cover shape", onchange, picture });
  return onchange;
}

describe("PictureTiles", () => {
  it("is a radio group named by its words, each option with its own picture", () => {
    mount();
    expect(screen.getByRole("radiogroup", { name: "Cover shape" })).toBeTruthy();
    const disc = screen.getByRole("radio", { name: "Disc" });
    expect(disc.getAttribute("aria-checked")).toBe("true");
    expect(disc.getAttribute("title")).toBe("A turning record");
    expect(disc.querySelector("[data-picture]")?.getAttribute("data-picture")).toBe("disc");
    expect(disc.querySelector("[data-picture]")?.closest("[aria-hidden=true]")).toBeTruthy();
    expect(screen.getByRole("radio", { name: "Sleeve" }).getAttribute("aria-checked")).toBe("false");
  });

  it("reports a click on another option, and none on the chosen one", async () => {
    const onchange = mount();
    await fireEvent.click(screen.getByRole("radio", { name: "Disc" }));
    expect(onchange).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("radio", { name: "Sleeve" }));
    expect(onchange.mock.calls).toEqual([["sleeve"]]);
  });

  it("has one tab stop, and moves and chooses with the arrows without leaking them", async () => {
    const onchange = mount();
    const radios = screen.getAllByRole("radio");
    expect(radios.map((radio) => radio.tabIndex)).toEqual([0, -1, -1]);
    const leaked = vi.fn();
    window.addEventListener("keydown", leaked);
    await fireEvent.keyDown(radios[0], { key: "ArrowLeft" });
    window.removeEventListener("keydown", leaked);
    expect(onchange.mock.calls).toEqual([["none"]]);
    await vi.waitFor(() => expect(document.activeElement).toBe(radios[2]));
    expect(leaked).not.toHaveBeenCalled();
  });
});