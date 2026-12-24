// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import type { FeatureId } from "./features";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), convertFileSrc: (path: string) => path }));

import { appearance } from "../appearance.svelte";
import { dialogs } from "../dialogs.svelte";
import { SIDEBAR_LAYOUT_KEY } from "../sidebarLayout.svelte";
import { installMemoryStorage } from "../test/memoryStorage";
import Welcome from "./Welcome.svelte";

const storage = installMemoryStorage();

const ALL: FeatureId[] = ["music", "sidebar", "connect", "playlists", "mixes"];
const NAMES = ["Your own music", "Arrange your sidebar", "TIDAL Connect", "OxiTide playlists", "Mixes"];

function open(landings: readonly FeatureId[] = ALL) {
  const calls = { onshown: vi.fn(), onnotes: vi.fn(), onclose: vi.fn() };
  render(Welcome, { version: "2.0", landings, ...calls });
  return { ...calls, dialog: screen.getByRole("dialog", { name: "Welcome to OxiTide 2.0" }) };
}

/// Lets the page arrive and its first step light.
async function settle(ms = 600) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}

const sleeve = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}\\. `) });
const current = () => document.querySelector(".line.current")?.textContent;
const caption = () => [...document.querySelectorAll(".caption.current p")].map((line) => line.textContent);
const heading = () => document.querySelector(".feature h2")?.textContent;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("ResizeObserver", class {
    observe() {}
    disconnect() {}
  });
  // jsdom has no Web Animations, which the transition and Arrange's plates ask for.
  Element.prototype.animate ??= (() => ({ cancel() {}, finished: Promise.resolve(), onfinish: null })) as never;
  Range.prototype.getClientRects ??= (() => []) as never;
  storage.clear();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the Welcome screen", () => {
  it("starts with every feature's sleeve, no page open, and counts as a dialog", async () => {
    const { onshown } = open();
    await settle();
    expect(onshown).toHaveBeenCalledOnce();
    expect(dialogs.count).toBe(1);
    for (const name of NAMES) {
      expect(sleeve(name).getAttribute("aria-current")).toBeNull();
    }
    expect(heading()).toBeUndefined();
  });

  it("says what the sleeve in front is, and only that", async () => {
    open();
    await settle();
    expect(caption()).toEqual(["Your own music", "Now you can also play your local files in OxiTide."]);
    await fireEvent.keyDown(document.body, { key: "ArrowRight" });
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    await settle();
    expect(caption()).toEqual(["Arrange your sidebar", "Put the sections in the order you like, and hide the ones you don't use."]);
    expect(document.querySelectorAll(".caption.current")).toHaveLength(1);
  });

  it("closes on a press beside the panel, not on one in it, on the title bar or under a dialog", async () => {
    const { onclose, dialog } = open();
    await settle();
    const veil = dialog.parentElement!;
    await fireEvent.mouseDown(dialog, { button: 0, clientY: 300 });
    await fireEvent.mouseDown(veil, { button: 0, clientY: 10 });
    await fireEvent.mouseDown(veil, { button: 2, clientY: 300 });
    expect(onclose).not.toHaveBeenCalled();
    const over = dialogs.register();
    await tick();
    expect(veil.inert).toBe(true);
    over();
    await tick();
    await fireEvent.mouseDown(veil, { button: 0, clientY: 300 });
    expect(onclose.mock.calls).toEqual([[null]]);
  });

  it("goes through every feature and ends with Get started", async () => {
    const { onclose } = open();
    await fireEvent.click(screen.getByRole("button", { name: "Show me around" }));
    await settle();
    const seen = [heading()];
    for (const next of NAMES.slice(1)) {
      await fireEvent.click(screen.getByRole("button", { name: `Up next: ${next}` }));
      await settle();
      seen.push(heading());
    }
    expect(seen).toEqual(NAMES);
    expect(onclose).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Get started" }));
    expect(onclose).toHaveBeenCalledWith(null);
  });

  it("marks the open page's sleeve, and only that one", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle();
    expect(document.querySelectorAll(".sleeve.here")).toHaveLength(1);
    expect(sleeve("TIDAL Connect").getAttribute("aria-current")).toBe("page");
    await fireEvent.click(sleeve("Your own music"));
    await settle();
    expect(heading()).toBe("Your own music");
    expect(sleeve("TIDAL Connect").getAttribute("aria-current")).toBeNull();
  });

  it("sends 'try it' to the feature's place, once", async () => {
    const { onclose } = open();
    await fireEvent.click(sleeve("OxiTide playlists"));
    await settle();
    const button = screen.getByRole("button", { name: "Make a playlist" });
    await fireEvent.click(button);
    await fireEvent.click(button);
    expect(onclose.mock.calls).toEqual([["playlists"]]);
    // The app behind is live again while this one fades.
    expect(dialogs.count).toBe(0);
  });

  it("offers no 'try it' where the shell has no such place (Rack)", async () => {
    open(["music", "playlists", "mixes"]);
    await fireEvent.click(sleeve("Arrange your sidebar"));
    await settle();
    expect(screen.queryByRole("button", { name: "Arrange my sidebar" })).toBeNull();
    expect(screen.getByText("Hi-Fi Rack has no sidebar. This works in the Atmosphere and Studio modes.")).toBeTruthy();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle();
    expect(screen.getByText(/^Hi-Fi Rack has no quality badge\./).textContent).toContain("Settings → Playback → Output");
    await fireEvent.click(sleeve("OxiTide playlists"));
    await settle();
    expect(screen.getByRole("button", { name: "Make a playlist" })).toBeTruthy();
    expect(screen.queryByText(/Hi-Fi Rack/)).toBeNull();
  });

  it("works by keyboard: arrows, Enter, Escape back, Escape out, and never the app's shortcuts", async () => {
    const { onclose } = open();
    const app = vi.fn((event: KeyboardEvent) => event.defaultPrevented);
    window.addEventListener("keydown", app);
    const press = async (key: string) => {
      await fireEvent.keyDown(document.activeElement ?? document.body, { key });
      await settle();
    };
    await press("ArrowRight");
    expect(document.activeElement).toBe(sleeve("Your own music"));
    await press("ArrowRight");
    expect(document.activeElement).toBe(sleeve("Arrange your sidebar"));
    await fireEvent.click(sleeve("Arrange your sidebar"), { detail: 0 });
    await settle();
    expect(current()).toBe("Point at the sidebar and click the pencil.");
    await press("ArrowDown");
    expect(current()).toBe("Drag a section to move it.");
    await press("ArrowRight");
    expect(heading()).toBe("TIDAL Connect");
    await press("Escape");
    expect(heading()).toBeUndefined();
    expect(document.activeElement).toBe(sleeve("TIDAL Connect"));
    expect(onclose).not.toHaveBeenCalled();
    await press("Escape");
    expect(onclose).toHaveBeenCalledWith(null);
    expect(app.mock.results.every((result) => result.value === true)).toBe(true);
    window.removeEventListener("keydown", app);
  });

  it("leaves the keys to a dialog opened over it", async () => {
    const { onclose, onnotes } = open();
    await fireEvent.click(screen.getByRole("button", { name: "Release notes" }));
    expect(onnotes).toHaveBeenCalledOnce();
    const over = dialogs.register();
    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(onclose).not.toHaveBeenCalled();
    over();
  });
});

describe("a page plays its steps", () => {
  const steps = () => [...document.querySelectorAll(".line")].findIndex((line) => line.classList.contains("current"));

  it("one after another, and stays on the last", async () => {
    open();
    await fireEvent.click(screen.getByRole("button", { name: "Show me around" }));
    const seen: number[] = [];
    for (let ms = 0; ms < 20_000; ms += 200) {
      await settle(200);
      if (steps() !== seen[seen.length - 1]) seen.push(steps());
    }
    expect(seen).toEqual([-1, 0, 1, 2]);
    expect(heading()).toBe("Your own music");
  });

  it("until the user clicks something", async () => {
    open();
    await fireEvent.click(sleeve("Arrange your sidebar"));
    await settle();
    await fireEvent.pointerDown(screen.getByRole("heading", { name: "Arrange your sidebar" }));
    await settle(20_000);
    expect(steps()).toBe(0);
  });

  it("until the user presses a key", async () => {
    open();
    await fireEvent.click(sleeve("Arrange your sidebar"));
    await settle();
    await fireEvent.keyDown(document.activeElement!, { key: "Shift" });
    await settle(4000);
    expect(steps()).toBe(1);
    await fireEvent.keyDown(document.activeElement!, { key: "Tab" });
    await settle(20_000);
    expect(steps()).toBe(1);
  });

  it("not at all with reduced motion", async () => {
    vi.spyOn(appearance, "reducedMotion", "get").mockReturnValue(true);
    open();
    await fireEvent.click(sleeve("OxiTide playlists"));
    await settle(20_000);
    expect(steps()).toBe(0);
  });
});

describe("going back", () => {
  it("Alt+Left and the mouse's Back lead to All features, and the app behind hears neither", async () => {
    const { onclose } = open();
    const app = vi.fn();
    window.addEventListener("mousedown", app);
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle();
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft", altKey: true });
    await settle();
    expect(heading()).toBeUndefined();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle();
    await fireEvent.mouseDown(screen.getByRole("heading", { name: "TIDAL Connect" }), { button: 3 });
    await settle();
    expect(heading()).toBeUndefined();
    // On the start there is nowhere further back.
    await fireEvent.mouseDown(document.querySelector(".start h1")!, { button: 3 });
    expect(await fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft", altKey: true })).toBe(false);
    expect(onclose).not.toHaveBeenCalled();
    expect(app).not.toHaveBeenCalled();
    window.removeEventListener("mousedown", app);
  });
});

describe("the TIDAL Connect page", () => {
  it("opens with the menu closed, so following the arrow to the badge opens it", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    const badge = screen.getByRole("button", { name: "Streaming quality" });
    expect(current()).toBe("The quality badge in the player bar opens the output menu.");
    expect(badge.getAttribute("aria-expanded")).toBe("false");
    await fireEvent.click(badge);
    await settle();
    expect(badge.getAttribute("aria-expanded")).toBe("true");
    expect(current()).toBe("The first time, turn on Show Connect devices.");
  });

  it("opens the menu by itself with its second step", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    const badge = screen.getByRole("button", { name: "Streaming quality" });
    expect(badge.getAttribute("aria-expanded")).toBe("false");
    await settle(3400);
    expect(current()).toBe("The first time, turn on Show Connect devices.");
    expect(badge.getAttribute("aria-expanded")).toBe("true");
  });

  it("leads back to the badge when its menu is closed", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    await fireEvent.click(screen.getByRole("button", { name: "The first time, turn on Show Connect devices." }));
    await settle();
    const badge = screen.getByRole("button", { name: "Streaming quality" });
    await fireEvent.click(badge);
    await settle();
    expect(badge.getAttribute("aria-expanded")).toBe("false");
    expect(current()).toBe("The quality badge in the player bar opens the output menu.");
    await fireEvent.click(badge);
    await settle();
    expect(current()).toBe("The first time, turn on Show Connect devices.");
  });

  it("casts when a speaker is picked, and Stop ends the cast", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    await fireEvent.click(screen.getByRole("button", { name: "Streaming quality" }));
    await settle();
    await fireEvent.click(screen.getByRole("button", { name: /^Show Connect devices/ }));
    await settle();
    expect(current()).toBe("Pick a speaker or streamer.");
    await fireEvent.click(screen.getByRole("button", { name: "Kitchen" }));
    await settle();
    expect(current()).toBe("It plays there, and OxiTide is the remote.");
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Kitchen" }));
    await settle();
    expect(screen.queryByRole("button", { name: /^Stop casting/ })).toBeNull();
    // Nothing plays there any more, so that step is not lit: the way back in is the badge.
    const badge = screen.getByRole("button", { name: "Streaming quality" });
    expect(current()).toBe("The quality badge in the player bar opens the output menu.");
    expect(document.activeElement).toBe(badge);
    // It opens the list again.
    await fireEvent.click(badge);
    await settle();
    expect(current()).toBe("Pick a speaker or streamer.");
    expect(screen.getByRole("button", { name: "Living room" })).toBeTruthy();
  });

  it("leads back to the badge when Stop ends the cast its last step acted out", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    await fireEvent.click(screen.getByRole("button", { name: "It plays there, and OxiTide is the remote." }));
    await settle();
    await fireEvent.click(screen.getByRole("button", { name: /^Stop casting/ }));
    await settle(20_000);
    expect(screen.queryByRole("button", { name: /^Stop casting/ })).toBeNull();
    expect(current()).toBe("The quality badge in the player bar opens the output menu.");
  });
});

describe("the Mixes page", () => {
  const row = () => screen.getByRole("button", { name: "Mixes" });
  const playlists = () => [...document.querySelectorAll(".sketch-sidebar .row .label")].map((label) => label.textContent);

  it("opens Mixes under Local, gets new picks and keeps one, by itself", async () => {
    open();
    await fireEvent.click(sleeve("Mixes"));
    await settle(700);
    expect(current()).toBe("Open Mixes in the sidebar, under Local.");
    expect(row().getAttribute("aria-current")).toBeNull();
    expect(screen.queryByRole("button", { name: /^On repeat/ })).toBeNull();
    await settle(900);
    expect(row().getAttribute("aria-current")).toBe("page");
    expect(screen.getByRole("button", { name: /^On repeat/ })).toBeTruthy();
    await settle(2600);
    expect(current()).toBe("New picks every day, from what you play and how it sounds.");
    await settle(3400);
    expect(current()).toBe("Save one as a playlist to keep it.");
    await settle(2000);
    expect(playlists()).toEqual(["On repeat", "Sunday records"]);
  });

  it("works by hand: the sidebar's entry, a mix, Save as playlist", async () => {
    open();
    await fireEvent.click(sleeve("Mixes"));
    await settle();
    await fireEvent.click(row());
    await settle();
    await fireEvent.click(screen.getByRole("button", { name: /^The 1990s/ }));
    await settle();
    expect(current()).toBe("Save one as a playlist to keep it.");
    expect(playlists()).toEqual(["Sunday records"]);
    await fireEvent.click(screen.getByRole("button", { name: "Save as playlist" }));
    await settle();
    expect(playlists()).toEqual(["The 1990s", "Sunday records"]);
    // The entry leads back to all of them, and nothing is kept any more.
    await fireEvent.click(row());
    await settle();
    expect(current()).toBe("Open Mixes in the sidebar, under Local.");
    expect(screen.getByRole("button", { name: /^Calm flow/ })).toBeTruthy();
    expect(playlists()).toEqual(["Sunday records"]);
  });

  it("sends 'try it' to the Mixes page", async () => {
    const { onclose } = open();
    await fireEvent.click(sleeve("Mixes"));
    await settle();
    await fireEvent.click(screen.getByRole("button", { name: "Open Mixes" }));
    expect(onclose.mock.calls).toEqual([["mixes"]]);
  });
});

describe("the sidebar's page", () => {
  it("acts the move out and works by hand, without touching the real sidebar's layout", async () => {
    open();
    await fireEvent.click(sleeve("Arrange your sidebar"));
    await settle();
    const lines = () => [...document.querySelectorAll<HTMLElement>("[data-source-row]")].map((el) => el.dataset.sourceRow);
    await fireEvent.click(screen.getByRole("button", { name: "Drag a section to move it." }));
    await settle(300);
    const before = lines();
    await settle(800);
    expect(before[before.length - 1]).toBe("local");
    expect(lines()[0]).toBe("local");
    const practice = screen.getByRole("group", { name: /^A copy to try things in/ });
    await fireEvent.click(within(practice).getByRole("button", { name: "Show TIDAL in the sidebar" }));
    await settle();
    expect(current()).toBe("Click its eye to hide it.");
    await fireEvent.keyDown(document.querySelector('[data-source-row="local"]')!, { key: "ArrowDown", altKey: true });
    await settle();
    expect(lines()[1]).toBe("local");
    expect(current()).toBe("Drag a section to move it.");
    // Opened, the playlists show with their pins and line, as in the app.
    await fireEvent.click(document.querySelector('[data-source-row="@own"]')!);
    expect(within(practice).getByRole("button", { name: "Pin Gym to the top" })).toBeTruthy();
    await fireEvent.click(within(practice).getByRole("radio", { name: "Switcher" }));
    await settle();
    expect(current()).toBe("Stack your sources, or switch between them.");
    await fireEvent.click(within(practice).getByRole("button", { name: "Done arranging the sidebar" }));
    await settle();
    expect(within(practice).queryByText("TIDAL")).toBeNull();
    expect(storage.getItem(SIDEBAR_LAYOUT_KEY)).toBeNull();
  });
});
