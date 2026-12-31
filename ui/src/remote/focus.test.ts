// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import Sheet from "./components/Sheet.svelte";
import { FRAME_KEY, REMOTE_KEY } from "./context";
import { adrift, focusOn, holder } from "./focus";
import { openFrame } from "./playerFixture";
import { textSize } from "./textSize.svelte";

afterEach(() => {
  cleanup();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

function key(name: string, into: Element = document.body) {
  const button = document.createElement("button");
  button.textContent = name;
  into.append(button);
  return button;
}

describe("the focus", () => {
  it("is adrift when nothing has it, or something that can no longer be used", () => {
    expect(adrift()).toBe(true);
    const box = document.createElement("div");
    document.body.append(box);
    const button = key("More", box);
    focusOn(button, true);
    expect(holder()).toBe(button);
    expect(adrift()).toBe(false);
    box.setAttribute("inert", "");
    expect(adrift()).toBe(true);
  });

  it("does not go to what is no longer there", () => {
    const [stays, gone] = [key("Stays"), key("Gone")];
    stays.focus();
    gone.remove();
    focusOn(gone, true);
    focusOn(null, true);
    expect(holder()).toBe(stays);
  });

  it("goes into a sheet, stays with the ones that follow, and goes back to what opened the first", async () => {
    const actions = new RemoteActions({} as RemoteApi);
    render(Sheet, { context: new Map<unknown, unknown>([[REMOTE_KEY, { actions }], [FRAME_KEY, openFrame()]]) });
    const more = key("More");
    more.focus();
    const item = (label: string, disabled = false) => ({ label, disabled, run: () => {} });
    actions.sheet = { title: "A song", items: [item("Play next")] };
    await waitFor(() => expect(holder()?.textContent).toContain("Play next"));
    // Its first item is still loading: the sheet itself has it.
    actions.sheet = { title: "Playlists", items: [item("Loading…", true)] };
    await waitFor(() => expect(holder()).toBe(screen.getByRole("dialog", { name: "Playlists" })));
    actions.sheet = null;
    await waitFor(() => expect(holder()).toBe(more));
  });
});

describe("the size of the phone's texts", () => {
  const large = () => document.documentElement.style.getPropertyValue("--large");

  it("is the usual one where nothing is laid out, and for smaller texts", () => {
    textSize.look();
    expect([textSize.times, large()]).toEqual([1, "0.00"]);
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(85);
    textSize.look();
    expect(textSize.times).toBe(1);
  });

  it("is what 100 px come out as", () => {
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(130);
    textSize.look();
    expect([textSize.times, large()]).toEqual([1.3, "0.30"]);
    expect(document.querySelector(".text-probe")).toBeNull();
  });
});
