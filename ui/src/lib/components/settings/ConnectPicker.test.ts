// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { PlaybackState } from "../../api";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

import { cast, CAST_BROWSE_MS } from "../../cast.svelte";
import { settingsJump, TIDAL_SIGN_IN_ROW } from "../../settingsJump.svelte";
import { createCastBackend, type CastBackend } from "../../test/castBackend";
import { fakePlayer, queueItem } from "../../test/fakes";
import ConnectPicker from "./ConnectPicker.svelte";

const DEN = { id: "txt-den", name: "Den" };
const KITCHEN = { id: "txt-kitchen", name: "Kitchen" };
const found = (device: { id: string; name: string }) => ({ ...device, model: null });
const FIREWALL = "Allow OxiTide on private networks if Windows asks.";

let backend: CastBackend;
const toasts = { show: vi.fn(() => 1) };

function mount(state: Partial<PlaybackState> = {}) {
  return render(ConnectPicker, { props: { player: fakePlayer(state), toasts } });
}

/// A device's row button, by the device's name.
const row = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}`) }) as HTMLButtonElement;

async function browsing() {
  await waitFor(() => expect(backend.sent("get_cast_devices")).toHaveLength(1));
}

beforeEach(() => {
  backend = createCastBackend();
  mocks.invoke.mockImplementation(backend.invoke);
  mocks.listen.mockImplementation(backend.listen);
  cast.reset();
  cast.connect({ toasts });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

describe("the Connect section", () => {
  it("is one line that turns it on while devices are off, and browses nothing", async () => {
    backend.settings = { ...backend.settings, show_devices: false };
    mount();
    expect(await screen.findByText("TIDAL Connect devices are hidden.")).toBeTruthy();
    expect(backend.sent("get_cast_devices")).toEqual([]);

    await fireEvent.click(screen.getByRole("button", { name: "Show Connect devices" }));
    await browsing();
    expect(backend.sent("set_connect_settings")).toEqual([
      { settings: { on_quit: "ask", show_devices: true, cast_log: false } },
    ]);
    expect(screen.queryByText("TIDAL Connect devices are hidden.")).toBeNull();
  });

  it("browses while it is on screen and stops when it leaves", async () => {
    const view = mount();
    await browsing();
    expect(screen.getByText("Looking for devices…")).toBeTruthy();
    expect(backend.sent("stop_cast_discovery")).toEqual([]);
    view.unmount();
    expect(backend.sent("stop_cast_discovery")).toHaveLength(1);
    await waitFor(() => expect(backend.listening("cast_devices_changed")).toBe(0));
  });

  it("shows the last device as looking until the browse finds it", async () => {
    backend.known = [{ ...DEN, last_used: 2 }, { ...KITCHEN, last_used: 1 }];
    mount();
    await browsing();
    await waitFor(() => expect(screen.getByText("Looking…")).toBeTruthy());
    expect(row("Den").disabled).toBe(true);
    // Only the newest known device stands in.
    expect(screen.queryByText("Kitchen")).toBeNull();

    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    await waitFor(() => expect(row("Den").disabled).toBe(false));
    expect(screen.queryByText("Looking…")).toBeNull();
    expect(row("Kitchen").disabled).toBe(false);
    // The TXT id is never shown.
    expect(document.body.textContent).not.toContain("txt-den");
  });

  it("says not found when the browse ends without it, and offers another search", async () => {
    vi.useFakeTimers();
    backend.known = [{ ...DEN, last_used: 2 }];
    mount();
    await vi.advanceTimersByTimeAsync(CAST_BROWSE_MS);
    expect(screen.getByText("Not found")).toBeTruthy();
    expect(row("Den").disabled).toBe(true);
    await fireEvent.click(screen.getByRole("button", { name: "Search again" }));
    await vi.advanceTimersByTimeAsync(0);
    expect(backend.sent("get_cast_devices")).toHaveLength(2);
    expect(screen.getByText("Looking…")).toBeTruthy();
  });

  it("says when nothing was found", async () => {
    vi.useFakeTimers();
    mount();
    await vi.advanceTimersByTimeAsync(CAST_BROWSE_MS);
    expect(screen.getByText("No devices found")).toBeTruthy();
  });

  it("disables a device with the reason", async () => {
    const queue = [queueItem("local:a")];
    mount({ queue, current: queue[0] });
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN)]);
    await waitFor(() => expect(screen.getByText("This queue has no TIDAL tracks")).toBeTruthy());
    expect(row("Den").disabled).toBe(true);
    // The element's own click, which a disabled button ignores as a pointer's would be.
    row("Den").click();
    expect(backend.sent("cast_to")).toEqual([]);
    expect(screen.queryByRole("button", { name: "Sign in to TIDAL" })).toBeNull();
  });

  // T68: signed out, "Sign in to TIDAL" is a button to TIDAL's sign-in form (Sources tab).
  it("offers TIDAL's sign-in while signed out, the device staying uncastable", async () => {
    cast.setSignedIn(false);
    mount({ queue: [queueItem(1)], current: queueItem(1) });
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN)]);
    await waitFor(() => expect(screen.getByText("Den")).toBeTruthy());
    expect(row("Den").disabled).toBe(true);
    row("Den").click();
    expect(backend.sent("cast_to")).toEqual([]);

    const signIn = screen.getByRole("button", { name: "Sign in to TIDAL" });
    // After the devices, so it reads as what to do about them.
    expect(row("Den").compareDocumentPosition(signIn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // A native button: in the tab order, Enter and Space press it.
    expect(signIn.tagName).toBe("BUTTON");
    signIn.focus();
    expect(document.activeElement).toBe(signIn);
    await fireEvent.click(signIn);
    expect(settingsJump.take()).toBe(TIDAL_SIGN_IN_ROW);
  });

  it("casts on a click, showing the connecting row", async () => {
    backend.hang.add("cast_to");
    mount();
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    await fireEvent.click(await screen.findByRole("button", { name: "Den" }));
    expect(backend.sent("cast_to")).toEqual([{ deviceId: "txt-den" }]);
    expect(screen.getByText("Connecting…")).toBeTruthy();
    // While a cast connects, the others wait (T66).
    expect(row("Kitchen").disabled).toBe(true);
    expect(screen.getByText("Wait until Den has connected")).toBeTruthy();
  });

  // T66: while a device plays, another is picked with no Stop first.
  it("lets another device be picked while one plays, which switches to it", async () => {
    await cast.start();
    backend.emit("cast_changed", { phase: "casting", device: DEN, notice: null, reattach_offer: null });
    mount({ cast: { device_id: DEN.id, device_name: DEN.name } });
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    await waitFor(() => expect(row("Kitchen").disabled).toBe(false));
    expect(screen.queryByText("Wait until Den has connected")).toBeNull();
    expect(screen.getByText("Playing now")).toBeTruthy();
    await fireEvent.click(row("Kitchen"));
    expect(backend.sent("cast_to")).toEqual([{ deviceId: "txt-kitchen" }]);
  });

  it("holds the other devices back while a switch connects", async () => {
    await cast.start();
    backend.emit("cast_changed", { phase: "connecting", device: KITCHEN, notice: null, reattach_offer: null });
    mount({ cast: { device_id: DEN.id, device_name: DEN.name } });
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    await waitFor(() => expect(screen.getByText("Wait until Kitchen has connected")).toBeTruthy());
    expect(row("Den").disabled).toBe(true);
    expect(row("Kitchen").disabled).toBe(true);
    expect(screen.getByText("Connecting…")).toBeTruthy();
  });

  it("toasts the translated code when casting fails", async () => {
    backend.fail.cast_to = "certificate_rejected: chain did not verify";
    mount();
    await browsing();
    backend.emit("cast_devices_changed", [found(DEN)]);
    await fireEvent.click(await screen.findByRole("button", { name: "Den" }));
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(
        "Den's certificate isn't from TIDAL, so nothing was sent to it.",
        { severity: "error" },
      ),
    );
    expect(row("Den").disabled).toBe(false);
  });

  it("checks the device being cast to and stops it", async () => {
    await cast.start();
    backend.emit("cast_changed", { phase: "casting", device: DEN, notice: null });
    mount({ cast: { device_id: DEN.id, device_name: DEN.name } });
    expect(await screen.findByText("Playing now")).toBeTruthy();
    // Its row stays though the browse has not found it.
    expect(screen.getByText("Den")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Den" }));
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
  });

  it("keeps the Stop of a running cast with devices switched off since", async () => {
    backend.settings = { ...backend.settings, show_devices: false };
    mount({ cast: { device_id: DEN.id, device_name: DEN.name } });
    expect(await screen.findByRole("button", { name: "Stop casting to Den" })).toBeTruthy();
    expect(backend.sent("get_cast_devices")).toEqual([]);
    expect(screen.queryByRole("button", { name: "Search again" })).toBeNull();
  });

  it("shows the firewall line on Windows until a device is known", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    const view = mount();
    expect(await screen.findByText(FIREWALL)).toBeTruthy();
    view.unmount();
    cast.reset();
    backend.known = [{ ...DEN, last_used: 1 }];
    mount();
    await screen.findByText("Den");
    expect(screen.queryByText(FIREWALL)).toBeNull();
  });

  it("never shows the firewall line off Windows", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (X11; Linux x86_64)");
    mount();
    await browsing();
    expect(screen.queryByText(FIREWALL)).toBeNull();
  });
});
