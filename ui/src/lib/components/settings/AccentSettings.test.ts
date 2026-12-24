// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

import { appearance } from "../../appearance.svelte";
import AccentSettings from "./AccentSettings.svelte";

const palette = (primary: string) => ({ primary, on_primary: "#000000", secondary: "#222222", tertiary: "#777777", backdrop: "#111111", ceiling_l: 0.05 });
const onerror = vi.fn();
/// What the backend makes of a colour: too dark a blue comes back lighter.
let fits: Record<string, string> = {};

beforeEach(async () => {
  fits = {};
  onerror.mockClear();
  mocks.invoke.mockReset().mockImplementation((command: string, args?: Record<string, string>) => {
    if (command === "accent_palette") return Promise.resolve(palette(fits[args!.color] ?? args!.color));
    if (command === "set_accent_custom") return Promise.resolve(args!.color);
    return Promise.resolve(null);
  });
  appearance.systemAccentChanged(null);
  await appearance.setAccent("cover");
  await appearance.setDynamicColor("full");
  await appearance.setAccentCustom("#e8a868");
  mocks.invoke.mockClear();
});
afterEach(cleanup);

const show = () => render(AccentSettings, { onerror });
const calls = (command: string) => mocks.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);

describe("AccentSettings", () => {
  it("offers the system's accent only where there is one", () => {
    show();
    expect(screen.queryByRole("radio", { name: "System" })).toBeNull();
    cleanup();
    appearance.systemAccentChanged("#1f9ede");
    show();
    expect(screen.getByRole("radio", { name: "System" })).toBeTruthy();
  });

  it("keeps System on the page when it is chosen and the desktop has none", async () => {
    await appearance.setAccent("system");
    show();
    expect(screen.getByRole("radio", { name: "System" }).getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText("Your system reports no accent color, so the cover's is used.")).toBeTruthy();
    expect(appearance.dynamicColor).toBe("full");
  });

  it("turns the cover's second colour off and on", async () => {
    show();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Second color" }));
    expect(calls("set_dynamic_color")).toEqual([{ mode: "accent" }]);
  });

  it("stores a typed code, and marks one that is not a colour", async () => {
    show();
    await fireEvent.click(screen.getByRole("radio", { name: "Custom" }));
    expect(calls("set_accent")).toEqual([{ source: "custom" }]);
    const field = await screen.findByRole("textbox", { name: "Color code" });
    await fireEvent.input(field, { target: { value: "nope" } });
    await fireEvent.change(field);
    expect(screen.getByRole("alert").textContent).toContain("isn't a color code");
    expect(calls("set_accent_custom")).toEqual([]);
    await fireEvent.input(field, { target: { value: "1F9EDE" } });
    await fireEvent.change(field);
    expect(calls("set_accent_custom")).toEqual([{ color: "#1f9ede" }]);
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(appearance.accentSeed).toBe("#1f9ede");
  });

  it("stores a slider's colour when it is let go", async () => {
    await appearance.setAccent("custom");
    mocks.invoke.mockClear();
    show();
    const hue = screen.getByRole("slider", { name: "Hue" });
    await fireEvent.input(hue, { target: { value: "250" } });
    expect(calls("set_accent_custom")).toEqual([]);
    expect((screen.getByRole("textbox") as HTMLInputElement).value).not.toBe("#e8a868");
    await fireEvent.change(hue, { target: { value: "250" } });
    expect(calls("set_accent_custom")).toHaveLength(1);
  });

  it("says when a colour had to be moved to stay readable", async () => {
    fits["#1e3a8a"] = "#7f9cf0";
    await appearance.setAccent("custom");
    show();
    expect(screen.queryByText("Shown lighter so it stays readable.")).toBeNull();
    await appearance.setAccentCustom("#1e3a8a");
    expect(await screen.findByText("Shown lighter so it stays readable.")).toBeTruthy();
  });
});
