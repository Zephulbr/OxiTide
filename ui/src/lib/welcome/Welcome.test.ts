// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import type { FeatureId } from "./features";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), convertFileSrc: (path: string) => path }));

import { dialogs } from "../dialogs.svelte";
import { SIDEBAR_LAYOUT_KEY } from "../sidebarLayout.svelte";
import { installMemoryStorage } from "../test/memoryStorage";
import Welcome from "./Welcome.svelte";

const storage = installMemoryStorage();

const ALL: FeatureId[] = ["music", "sidebar", "connect", "playlists"];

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
});

describe("the Welcome screen", () => {
  it("starts with every feature's sleeve, no page open, and counts as a dialog", async () => {
    const { onshown } = open();
    await settle();
    expect(onshown).toHaveBeenCalledOnce();
    expect(dialogs.count).toBe(1);
    for (const name of ["Your own music", "Arrange your sidebar", "TIDAL Connect", "OxiTide playlists"]) {
      expect(sleeve(name).getAttribute("aria-current")).toBeNull();
    }
    expect(heading()).toBeUndefined();
  });

  it("goes through every feature and ends with Get started", async () => {
    const { onclose } = open();
    await fireEvent.click(screen.getByRole("button", { name: "Show me around" }));
    await settle();
    const seen = [heading()];
    for (const next of ["Arrange your sidebar", "TIDAL Connect", "OxiTide playlists"]) {
      await fireEvent.click(screen.getByRole("button", { name: `Up next: ${next}` }));
      await settle();
      seen.push(heading());
    }
    expect(seen).toEqual(["Your own music", "Arrange your sidebar", "TIDAL Connect", "OxiTide playlists"]);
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
    open(["music", "playlists"]);
    await fireEvent.click(sleeve("Arrange your sidebar"));
    await settle();
    expect(screen.queryByRole("button", { name: "Arrange my sidebar" })).toBeNull();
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

describe("the TIDAL Connect page", () => {
  it("opens on the menu, casts when a speaker is picked, and Stop ends the cast", async () => {
    open();
    await fireEvent.click(sleeve("TIDAL Connect"));
    await settle(900);
    expect(current()).toBe("The first time, turn on Show Connect devices.");
    await fireEvent.click(screen.getByRole("button", { name: /^Show Connect devices/ }));
    await settle();
    expect(current()).toBe("Pick a speaker or streamer.");
    await fireEvent.click(screen.getByRole("button", { name: "Kitchen" }));
    await settle();
    expect(current()).toBe("It plays there, and OxiTide is the remote.");
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Kitchen" }));
    await settle();
    expect(screen.queryByRole("button", { name: /^Stop casting/ })).toBeNull();
    // The badge opens the list again.
    await fireEvent.click(screen.getByRole("button", { name: "Streaming quality" }));
    await settle();
    expect(screen.getByRole("button", { name: "Living room" })).toBeTruthy();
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
    await fireEvent.click(within(practice).getByRole("radio", { name: "Switcher" }));
    await fireEvent.click(within(practice).getByRole("button", { name: "Done arranging the sidebar" }));
    await settle();
    expect(within(practice).queryByText("TIDAL")).toBeNull();
    expect(storage.getItem(SIDEBAR_LAYOUT_KEY)).toBeNull();
  });
});
