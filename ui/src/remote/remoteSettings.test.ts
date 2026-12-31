// @vitest-environment jsdom
import { cleanup, fireEvent, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import RemoteSettings from "./components/RemoteSettings.svelte";
import { keepsThings, mount } from "./pageFixture";
import { followSystemTheme, theme } from "./theme.svelte";

/// Light or dark (RM2-D35): the phone's own, or the one that is chosen here.

let kept: Map<string, string>;
let phone: { matches: boolean; tell: () => void };

beforeEach(() => {
  kept = keepsThings();
  phone = { matches: true, tell: () => {} };
  vi.stubGlobal("matchMedia", () => ({
    get matches() {
      return phone.matches;
    },
    addEventListener: (_: string, tell: () => void) => (phone.tell = tell),
  }));
  theme.choose("phone");
  followSystemTheme();
  mount(RemoteSettings);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const shown = () => [document.documentElement.dataset.theme, document.documentElement.style.colorScheme, theme.current];
const choices = () => within(screen.getByRole("group", { name: "Theme" }));
const choose = (name: string | RegExp) => fireEvent.click(choices().getByRole("button", { name }));
const turn = async (dark: boolean) => {
  phone.matches = dark;
  phone.tell();
  await Promise.resolve();
};

describe("the theme", () => {
  it("is the phone's, and says which that is", async () => {
    expect(shown()).toEqual(["dark", "dark", "dark"]);
    expect(choices().getByRole("button", { pressed: true }).textContent).toContain("Now: Dark");
    await turn(false);
    expect(shown()).toEqual(["light", "light", "light"]);
    expect(choices().getByRole("button", { pressed: true }).textContent).toContain("Now: Light");
  });

  it("is the chosen one, whatever the phone does, until the phone's is chosen again", async () => {
    await choose("Light");
    expect(shown()).toEqual(["light", "light", "light"]);
    await turn(false);
    await turn(true);
    expect(shown()).toEqual(["light", "light", "light"]);
    await choose(/Same as the phone/);
    expect(shown()).toEqual(["dark", "dark", "dark"]);
  });

  it("is still there when the page is loaded again", async () => {
    await choose("Light");
    vi.resetModules();
    expect((await import("./theme.svelte")).theme.choice).toBe("light");
    kept.set("oxi.theme", '"mauve"');
    vi.resetModules();
    expect((await import("./theme.svelte")).theme.choice).toBe("phone");
  });
});
