// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { ConnectSettingsDto, KnownCastDeviceDto } from "../../api";

// The backend commands (T57) are mocked at `invoke`, so the test also pins the command
// names and argument shapes `api.ts` sends (plan 2026-11-28, "T57 and T58").
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  backend: {
    settings: null as unknown,
    known: [] as unknown[],
    report: "",
  },
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

import ConnectSettings from "./ConnectSettings.svelte";

const DEFAULTS: ConnectSettingsDto = { on_quit: "ask", show_devices: false, cast_log: false };
const LOUNGE: KnownCastDeviceDto = { id: "txt-id-1", name: "Lounge streamer", last_used: 1_764_300_000 };
const KITCHEN: KnownCastDeviceDto = { id: "txt-id-2", name: "Kitchen", last_used: 1_764_200_000 };

const toasts = { show: vi.fn(() => 1) };
const writeText = vi.fn(async (_text: string) => {});

function route(command: string, args?: Record<string, unknown>): Promise<unknown> {
  switch (command) {
    case "get_connect_settings":
      return Promise.resolve(mocks.backend.settings);
    case "set_connect_settings":
      mocks.backend.settings = args?.settings;
      return Promise.resolve(null);
    case "get_known_cast_devices":
      return Promise.resolve(mocks.backend.known);
    case "forget_cast_device":
      mocks.backend.known = mocks.backend.known.filter((d) => (d as KnownCastDeviceDto).id !== args?.deviceId);
      return Promise.resolve(null);
    case "get_cast_report":
      return Promise.resolve(mocks.backend.report);
    default:
      return Promise.reject(`unexpected command ${command}`);
  }
}

function calls(command: string): unknown[] {
  return mocks.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
}

function toggle(name: string): HTMLInputElement {
  return screen.getByRole("checkbox", { name }) as HTMLInputElement;
}

function option(name: string): HTMLButtonElement {
  const group = screen.getByRole("group", { name: "When I quit while casting" });
  return within(group).getByRole("button", { name }) as HTMLButtonElement;
}

async function mount() {
  render(ConnectSettings, { props: { toasts } });
  await waitFor(() => expect(toggle("Show Connect devices").disabled).toBe(false));
}

beforeEach(() => {
  mocks.backend.settings = { ...DEFAULTS };
  mocks.backend.known = [];
  mocks.backend.report = "";
  mocks.invoke.mockImplementation(route);
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

describe("TIDAL Connect settings", () => {
  it("shows the defaults the backend answers", async () => {
    await mount();
    expect(toggle("Show Connect devices").checked).toBe(false);
    expect(toggle("Keep a cast log").checked).toBe(false);
    expect(option("Ask").getAttribute("aria-pressed")).toBe("true");
    expect(option("Stop the device").getAttribute("aria-pressed")).toBe("false");
    expect(option("Leave it playing").getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByText("What happens to the device when you quit OxiTide during a cast.")).toBeTruthy();
    expect(screen.queryByText(/may stop after a while/)).toBeNull();
    expect(screen.getByText(/EQ, crossfade, AutoMix, ReplayGain and bit-perfect output don't apply/)).toBeTruthy();
  });

  it("shows stored values, and the warning line under Leave it playing", async () => {
    mocks.backend.settings = { on_quit: "leave", show_devices: true, cast_log: true };
    await mount();
    expect(toggle("Show Connect devices").checked).toBe(true);
    expect(toggle("Keep a cast log").checked).toBe(true);
    expect(option("Leave it playing").getAttribute("aria-pressed")).toBe("true");
    expect(
      screen.getByText("The device keeps playing after OxiTide closes, but it may stop after a while."),
    ).toBeTruthy();
  });

  it("keeps the controls disabled until the settings are read", async () => {
    mocks.invoke.mockImplementation((command: string, args?: Record<string, unknown>) =>
      command === "get_connect_settings" ? new Promise(() => {}) : route(command, args),
    );
    render(ConnectSettings, { props: { toasts } });
    expect(toggle("Show Connect devices").disabled).toBe(true);
    expect(toggle("Keep a cast log").disabled).toBe(true);
    expect(option("Ask").disabled).toBe(true);
    await fireEvent.click(toggle("Show Connect devices"));
    expect(calls("set_connect_settings")).toEqual([]);
  });

  it("writes the whole settings object on every change", async () => {
    await mount();
    await fireEvent.click(toggle("Show Connect devices"));
    await fireEvent.click(option("Stop the device"));
    await fireEvent.click(toggle("Keep a cast log"));
    await fireEvent.click(option("Leave it playing"));
    await waitFor(() => expect(calls("set_connect_settings")).toHaveLength(4));
    expect(calls("set_connect_settings")).toEqual([
      { settings: { on_quit: "ask", show_devices: true, cast_log: false } },
      { settings: { on_quit: "stop", show_devices: true, cast_log: false } },
      { settings: { on_quit: "stop", show_devices: true, cast_log: true } },
      { settings: { on_quit: "leave", show_devices: true, cast_log: true } },
    ]);
    expect(toggle("Show Connect devices").checked).toBe(true);
    expect(option("Leave it playing").getAttribute("aria-pressed")).toBe("true");
  });

  it("puts the value back and says why when a write fails", async () => {
    await mount();
    mocks.invoke.mockImplementation((command: string, args?: Record<string, unknown>) =>
      command === "set_connect_settings" ? Promise.reject("config is read-only") : route(command, args),
    );
    await fireEvent.click(toggle("Keep a cast log"));
    await waitFor(() => expect(toggle("Keep a cast log").checked).toBe(false));
    expect(toasts.show).toHaveBeenCalledWith(expect.stringContaining("config is read-only"), { severity: "error" });
  });
});

describe("known devices", () => {
  it("lists the devices by name, newest use first, as the backend orders them", async () => {
    mocks.backend.known = [LOUNGE, KITCHEN];
    await mount();
    const items = await screen.findAllByRole("listitem");
    expect(items.map((item) => item.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "Lounge streamer Forget",
      "Kitchen Forget",
    ]);
    expect(screen.getByText("Your phone can cast only to these.")).toBeTruthy();
    // The device's TXT id is never shown.
    expect(document.body.textContent).not.toContain("txt-id-1");
  });

  it("forgets a device without asking and drops its row", async () => {
    mocks.backend.known = [LOUNGE, KITCHEN];
    await mount();
    await fireEvent.click(await screen.findByRole("button", { name: "Forget Lounge streamer" }));
    await waitFor(() => expect(screen.queryByText("Lounge streamer")).toBeNull());
    expect(calls("forget_cast_device")).toEqual([{ deviceId: "txt-id-1" }]);
    expect(screen.getByText("Kitchen")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("keeps the row and says why when forgetting fails", async () => {
    mocks.backend.known = [LOUNGE];
    await mount();
    mocks.invoke.mockImplementation((command: string, args?: Record<string, unknown>) =>
      command === "forget_cast_device" ? Promise.reject("config is read-only") : route(command, args),
    );
    await fireEvent.click(await screen.findByRole("button", { name: "Forget Lounge streamer" }));
    await waitFor(() => expect(toasts.show).toHaveBeenCalled());
    expect(screen.getByText("Lounge streamer")).toBeTruthy();
  });

  it("says what the list is for while it is empty", async () => {
    await mount();
    expect(
      await screen.findByText(
        "Devices you cast to from this PC appear here. Your phone can cast only to these.",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("list")).toBeNull();
  });

  it("shows the firewall line on Windows until a device is known", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    await mount();
    expect(await screen.findByText("Allow OxiTide on private networks if Windows asks.")).toBeTruthy();
    cleanup();
    mocks.backend.known = [LOUNGE];
    await mount();
    await screen.findByText("Lounge streamer");
    expect(screen.queryByText("Allow OxiTide on private networks if Windows asks.")).toBeNull();
  });

  it("never shows the firewall line off Windows", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (X11; Linux x86_64)");
    await mount();
    await screen.findByText(/Devices you cast to from this PC/);
    expect(screen.queryByText("Allow OxiTide on private networks if Windows asks.")).toBeNull();
  });
});

describe("the cast report", () => {
  it("copies the report text and confirms it", async () => {
    mocks.backend.report = "OxiTide 2.0.0-6 (preview)\nCastStarted: 1\n";
    await mount();
    await fireEvent.click(screen.getByRole("button", { name: "Copy cast report" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("OxiTide 2.0.0-6 (preview)\nCastStarted: 1\n"));
    expect(calls("get_cast_report")).toHaveLength(1);
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith("Cast report copied", { severity: "success" }));
  });

  it("says so when the report cannot be read", async () => {
    await mount();
    mocks.invoke.mockImplementation((command: string, args?: Record<string, unknown>) =>
      command === "get_cast_report" ? Promise.reject("the log could not be read") : route(command, args),
    );
    await fireEvent.click(screen.getByRole("button", { name: "Copy cast report" }));
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(expect.stringContaining("the log could not be read"), {
        severity: "error",
      }),
    );
    expect(writeText).not.toHaveBeenCalled();
  });
});
