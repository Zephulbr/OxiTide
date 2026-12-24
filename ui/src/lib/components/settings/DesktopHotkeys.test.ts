// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { HotkeyStatus } from "../../api";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

import type { Toasts } from "../../toasts.svelte";
import DesktopHotkeys from "./DesktopHotkeys.svelte";

const ACTIONS = ["play_pause", "next", "prev", "volume_up", "volume_down", "show_hide"];
const commands = Object.fromEntries(ACTIONS.map((a) => [a, `oxitide-app --${a}`]));
const toasts = { show: vi.fn(() => 1) };
const writeText = vi.fn(async (_text: string) => {});

function show(status: Partial<HotkeyStatus>) {
  const full: HotkeyStatus = { way: "portal", phase: "idle", keys: {}, can_change: false, commands, ...status };
  return render(DesktopHotkeys, { status: full, toasts: toasts as unknown as Toasts });
}

beforeEach(() => {
  mocks.invoke.mockReset().mockResolvedValue(null);
  toasts.show.mockClear();
  writeText.mockClear();
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
});
afterEach(cleanup);

describe("DesktopHotkeys", () => {
  it("asks the desktop for the hotkeys only when the button is pressed", async () => {
    show({});
    expect(mocks.invoke).not.toHaveBeenCalled();
    expect(screen.getAllByText("Not set")).toHaveLength(6);
    await fireEvent.click(screen.getByRole("button", { name: "Set up…" }));
    expect(mocks.invoke).toHaveBeenCalledWith("set_up_portal_hotkeys");
  });

  it("shows the commands while the desktop has not answered", () => {
    show({ phase: "waiting" });
    expect(screen.queryByRole("button", { name: "Set up…" })).toBeNull();
    expect(screen.getByText("oxitide-app --next")).toBeTruthy();
  });

  it("shows the desktop's keys, and its dialog where it has one", async () => {
    const { rerender } = show({ phase: "ready", keys: { next: "Meta+N" }, can_change: true });
    expect(screen.getByText("Meta+N")).toBeTruthy();
    expect(screen.getAllByText("Not set")).toHaveLength(5);
    await fireEvent.click(screen.getByRole("button", { name: "Change…" }));
    expect(mocks.invoke).toHaveBeenCalledWith("change_portal_hotkeys");
    await rerender({ status: { way: "portal", phase: "ready", keys: {}, can_change: false, commands } });
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByText("Change these keys in your desktop's keyboard settings.")).toBeTruthy();
  });

  it("offers commands to copy where there is no portal", async () => {
    show({ way: "commands" });
    expect(screen.getByText("Global hotkeys aren't available in this session")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Copy command: Next track" }));
    expect(writeText).toHaveBeenCalledWith("oxitide-app --next");
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith("Copied", { severity: "success" }));
  });
});
