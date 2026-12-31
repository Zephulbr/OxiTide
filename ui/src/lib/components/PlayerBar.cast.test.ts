// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { PlaybackState } from "../api";
import type { Favorites } from "../favorites.svelte";
import type { Mini } from "../mini.svelte";
import type { Nav } from "../nav.svelte";
import type { SleepTimer } from "../sleepTimer.svelte";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

import { cast } from "../cast.svelte";
import { castStart } from "../castStart.svelte";
import { castTier } from "../castTier.svelte";
import { menu } from "../menu.svelte";
import { outputDevices } from "../outputDeviceStore.svelte";
import { playSource } from "../playSource.svelte";
import { settingsJump, TIDAL_SIGN_IN_ROW } from "../settingsJump.svelte";
import { outputMenuRequest } from "../shellRequests.svelte";
import { createCastBackend, type CastBackend } from "../test/castBackend";
import { fakePlayer, queueItem } from "../test/fakes";
import ContextMenu from "./ContextMenu.svelte";
import PlayerBar from "./PlayerBar.svelte";

const DEN = { id: "txt-den", name: "Den" };
const KITCHEN = { id: "txt-kitchen", name: "Kitchen" };
const CAST = { device_id: DEN.id, device_name: DEN.name };
const found = (device: { id: string; name: string }) => ({ ...device, model: null });

const OUTPUTS = {
  system_default: { now: null, mode: "shared" },
  devices: [
    {
      id: "dac",
      name: "USB DAC",
      system_name: "USB DAC",
      group: "wasapi",
      kind: "usb",
      transport: "usb",
      is_default: false,
      connected: true,
      wrapper: false,
      present: true,
      caps: null,
      prefs: { nickname: "", icon: "", pinned: true, hidden: false, mode: "shared" },
    },
  ],
  pinned: ["dac"],
  selected: "dac",
  icons: true,
  volume_warning: true,
  moved: [],
};

let backend: CastBackend;
const toasts = { show: vi.fn(() => 1), dismiss: vi.fn(), toasts: [] };

function setup(state: Partial<PlaybackState> = {}) {
  const player = fakePlayer(state);
  const nav = { route: { name: "home" }, queueOpen: false, goto: vi.fn(), closeNowPlaying: vi.fn() };
  const view = render(PlayerBar, {
    player,
    qualityDisplay: "detailed",
    favorites: { hasTrack: () => false, toggleTrack: vi.fn() } as unknown as Favorites,
    nav: nav as unknown as Nav,
    mini: { enter: vi.fn() } as unknown as Mini,
    sleepTimer: { mode: "off", remainingMs: null, totalMinutes: null } as unknown as SleepTimer,
    toasts,
  });
  render(ContextMenu, { menu });
  return { player, view, nav };
}

const plate = (container: HTMLElement) => container.querySelector<HTMLButtonElement>(".plate")!;

async function openMenu(container: HTMLElement) {
  await fireEvent.click(plate(container));
  await screen.findByRole("menu");
}

const item = (name: RegExp) => screen.getByRole("menuitem", { name }) as HTMLButtonElement;

beforeEach(() => {
  backend = createCastBackend();
  backend.extra.get_output_devices = () => OUTPUTS;
  backend.extra.set_output_device = () => null;
  backend.extra.get_track = () => ({ audioQuality: "LOSSLESS", mediaMetadata: { tags: [] } });
  mocks.invoke.mockImplementation(backend.invoke);
  mocks.listen.mockImplementation(backend.listen);
  cast.reset();
  castTier.reset();
  castStart.reset();
  cast.connect({ toasts });
  outputDevices.set(OUTPUTS as never);
});

afterEach(() => {
  cleanup();
  menu.close(false);
  playSource.set(null);
  vi.clearAllMocks();
});

describe("PlayerBar: asked for the output menu (the Welcome screen's button)", () => {
  it("opens it from the quality badge, once", async () => {
    await cast.loadSettings();
    const { view } = setup();
    outputMenuRequest.ask();
    await screen.findByRole("menu");
    expect(menu.open?.opener).toBe(plate(view.container));
    expect(outputMenuRequest.pending).toBe(false);
    menu.close();
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });
});

describe("PlayerBar: the quality menu's Connect section", () => {
  it("is one line that turns it on, and stays open to show the devices", async () => {
    backend.settings = { ...backend.settings, show_devices: false };
    await cast.loadSettings();
    const { view } = setup();
    await openMenu(view.container);
    expect(backend.sent("get_cast_devices")).toEqual([]);

    await fireEvent.click(item(/Show Connect devices/));
    await waitFor(() => expect(backend.sent("get_cast_devices")).toHaveLength(1));
    expect(screen.getByRole("menu")).toBeTruthy();
    await waitFor(() => expect(item(/Looking for devices/)).toBeTruthy());
    expect(screen.queryByRole("menuitem", { name: /Show Connect devices/ })).toBeNull();
  });

  it("browses while open, follows the devices and stops with the menu", async () => {
    await cast.loadSettings();
    const { view } = setup();
    expect(backend.sent("get_cast_devices")).toEqual([]);
    await openMenu(view.container);
    await waitFor(() => expect(backend.sent("get_cast_devices")).toHaveLength(1));

    backend.emit("cast_devices_changed", [found(DEN)]);
    await waitFor(() => expect(item(/^Den/).disabled).toBe(false));
    // Under the PC's outputs, above the output settings.
    const names = screen.getAllByRole("menuitem").map((node) => node.textContent!.trim());
    const at = (start: string) => names.findIndex((name) => name.startsWith(start));
    expect(at("USB DAC")).toBeLessThan(at("Den"));
    expect(at("Den")).toBeLessThan(at("Output settings"));

    menu.close();
    await waitFor(() => expect(backend.sent("stop_cast_discovery")).toHaveLength(1));
    expect(backend.sent("get_cast_devices")).toHaveLength(1);
  });

  it("reads the settings on the first open when nothing has yet", async () => {
    const { view } = setup();
    await openMenu(view.container);
    await waitFor(() => expect(backend.sent("get_cast_devices")).toHaveLength(1));
  });

  it("casts to a device and toasts a failure by its code", async () => {
    await cast.loadSettings();
    backend.fail.cast_to = "not_found: no answer from 192.168.1.9";
    const { view } = setup();
    await openMenu(view.container);
    await waitFor(() => expect(backend.listening("cast_devices_changed")).toBe(1));
    backend.emit("cast_devices_changed", [found(DEN)]);
    await waitFor(() => expect(item(/^Den/)).toBeTruthy());
    await fireEvent.click(item(/^Den/));
    expect(backend.sent("cast_to")).toEqual([{ deviceId: "txt-den" }]);
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(
        "Den didn't answer. Check that it is on and on the same network.",
        { severity: "error" },
      ),
    );
  });

  it("checks the device being cast to, offers its Stop, and unchecks the PC output", async () => {
    await cast.loadSettings();
    const { view } = setup({ cast: CAST });
    await openMenu(view.container);
    await waitFor(() => expect(backend.listening("cast_devices_changed")).toBe(1));
    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    // T66: another device can be picked while one plays (it was disabled).
    await waitFor(() => expect(item(/^Kitchen/).disabled).toBe(false));
    expect(item(/^Den/).classList.contains("selected")).toBe(true);
    expect(item(/^Den/).textContent).toContain("Playing now");
    expect(item(/^USB DAC/).classList.contains("selected")).toBe(false);
    // The cast keeps the tier it was loaded with.
    expect(item(/Lossless/i).disabled).toBe(true);
    expect(screen.getByText(/Playing on Den\. The device streams from TIDAL itself/)).toBeTruthy();

    await fireEvent.click(item(/^Stop casting to Den$/));
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("switches to another device while one plays, with no Stop first", async () => {
    await cast.loadSettings();
    const { view } = setup({ cast: CAST });
    await openMenu(view.container);
    await waitFor(() => expect(backend.listening("cast_devices_changed")).toBe(1));
    backend.emit("cast_devices_changed", [found(DEN), found(KITCHEN)]);
    await waitFor(() => expect(item(/^Kitchen/).disabled).toBe(false));
    await fireEvent.click(item(/^Kitchen/));
    expect(backend.sent("cast_to")).toEqual([{ deviceId: "txt-kitchen" }]);
    expect(backend.sent("stop_cast")).toEqual([]);
  });

  // T66: a PC output picked while casting moves playback back to the PC (the backend
  // stops the cast); the output playing before the cast counts too.
  it("picks the PC output while casting, the current one too", async () => {
    await cast.loadSettings();
    const { view } = setup({ cast: CAST });
    await openMenu(view.container);
    await fireEvent.click(item(/^USB DAC/));
    expect(backend.sent("set_output_device")).toEqual([{ deviceId: "dac" }]);
  });

  // T68: signed out, the section's "Sign in to TIDAL" goes to TIDAL's sign-in form and
  // closes the menu; the devices stay listed and not castable.
  it("goes to TIDAL's sign-in while signed out, from the keyboard too", async () => {
    await cast.loadSettings();
    cast.setSignedIn(false);
    const { view, nav } = setup({ queue: [queueItem(1)] });
    await openMenu(view.container);
    await waitFor(() => expect(backend.listening("cast_devices_changed")).toBe(1));
    backend.emit("cast_devices_changed", [found(DEN)]);
    await waitFor(() => expect(item(/^Den/)).toBeTruthy());
    expect(item(/^Den/).disabled).toBe(true);
    expect(item(/^Den/).textContent?.trim()).toBe("Den");
    const signIn = item(/^Sign in to TIDAL$/);
    expect(signIn.disabled).toBe(false);
    // Right under the devices, before the output settings.
    const names = screen.getAllByRole("menuitem").map((node) => node.textContent!.trim());
    expect(names.indexOf("Sign in to TIDAL")).toBe(names.indexOf("Den") + 1);

    // The last item is Output settings; one up is the sign-in.
    const panel = screen.getByRole("menu");
    await fireEvent.keyDown(panel, { key: "End" });
    await fireEvent.keyDown(panel, { key: "ArrowUp" });
    await fireEvent.keyDown(panel, { key: "Enter" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
    expect(nav.closeNowPlaying).toHaveBeenCalled();
    expect(settingsJump.take()).toBe(TIDAL_SIGN_IN_ROW);
    expect(backend.sent("cast_to")).toEqual([]);
  });

  it("offers no sign-in while signed in", async () => {
    await cast.loadSettings();
    const { view } = setup();
    await openMenu(view.container);
    expect(screen.queryByRole("menuitem", { name: /Sign in to TIDAL/ })).toBeNull();
  });

  it("leaves the current PC output alone while the PC plays", async () => {
    await cast.loadSettings();
    const { view } = setup();
    await openMenu(view.container);
    await fireEvent.click(item(/^USB DAC/));
    expect(backend.sent("set_output_device")).toEqual([]);
  });
});

describe("PlayerBar: while casting", () => {
  // The owner, 2026-12-01: the chip sits in the controls row, right of the transport,
  // and the bar keeps its height (no row of its own above the controls).
  it("sets the chip in the controls row, right of the transport", () => {
    const { view } = setup({ cast: CAST });
    const chip = view.container.querySelector(".cast-strip")!;
    const slot = chip.parentElement!;
    expect(slot.classList.contains("cast-slot")).toBe(true);
    const zone = slot.parentElement!;
    expect(zone.classList.contains("right")).toBe(true);
    // First in the right zone, so it sits between the transport and the queue button.
    expect(zone.firstElementChild).toBe(slot);
    expect(zone.previousElementSibling?.classList.contains("center")).toBe(true);
    expect(zone.parentElement?.classList.contains("row")).toBe(true);
    // Nothing of the cast's stands outside the row.
    const bar = view.container.querySelector(".player")!;
    expect([...bar.children].some((child) => child.classList.contains("cast-strip"))).toBe(false);
    expect(chip.getAttribute("title")).toBe("Playing on Den");
    // The bar shows the device's name beside the cast mark; the sentence is the status.
    expect(chip.querySelector(".text")?.textContent?.trim()).toBe("Den");
    expect(chip.querySelector(".text")?.getAttribute("aria-hidden")).toBe("true");
    const stop = screen.getByRole("button", { name: "Stop casting to Den" });
    expect(stop.getAttribute("title")).toBe("Stop casting to Den");
    expect(stop.textContent?.trim()).toBe("Stop");
  });

  it("keeps the chip with nothing loaded on the PC", () => {
    setup({ cast: CAST, current: null });
    expect(screen.getByRole("status").textContent?.trim()).toBe("Playing on Den");
    expect(screen.getByRole("button", { name: "Stop casting to Den" })).toBeTruthy();
  });

  it("shows the chip, keeps the third line and marks the plate", async () => {
    playSource.set({ kind: "playlist", name: "Road trip", route: { name: "playlist", id: "p1" } }, ["tidal:1"]);
    const state = { cast: CAST, preferred_quality: "max" as const, stream: null };
    const { view, player } = setup(state);
    expect(screen.getByRole("status").textContent?.trim()).toBe("Playing on Den");
    // The song stays, and the third line is "From …" as on the PC: the chip alone names
    // the device (the owner, 2026-11-30; T66).
    expect(screen.getByText("Track 1")).toBeTruthy();
    expect(screen.getByText("Road trip")).toBeTruthy();
    expect(view.container.querySelector(".cast-line")).toBeNull();
    expect(view.container.querySelector(".now")?.textContent).not.toContain("Den");

    castTier.observe(player.state);
    await waitFor(() => expect(plate(view.container).textContent?.trim()).toBe("LOSSLESS"));
    expect(view.container.querySelector(".now")?.textContent).not.toContain("Den");
    const button = plate(view.container);
    expect(button.classList.contains("casting")).toBe(true);
    expect(button.textContent?.trim()).toBe("LOSSLESS");
    expect(button.getAttribute("aria-label")).toBe("Output: casting to Den, LOSSLESS");
    expect(view.container.querySelector(".player")?.classList.contains("casting")).toBe(true);
  });

  it("stops from the chip", async () => {
    setup({ cast: CAST });
    await fireEvent.click(screen.getByRole("button", { name: "Stop casting to Den" }));
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
  });

  it("follows the phases, before the engine hands over too", async () => {
    await cast.start();
    const { view } = setup();
    expect(view.container.querySelector(".cast-strip")).toBeNull();
    const phase = (name: string) =>
      backend.emit("cast_changed", { phase: name, device: name === "idle" ? null : DEN, notice: null });

    phase("connecting");
    await waitFor(() => expect(screen.getByText("Connecting to Den…")).toBeTruthy());
    expect(screen.queryByRole("button", { name: "Stop casting to Den" })).toBeNull();
    // Still playing on the PC: the "From …" line and the plain plate stay.
    expect(view.container.querySelector(".cast-line")).toBeNull();
    expect(plate(view.container).classList.contains("casting")).toBe(false);

    phase("reconnecting");
    await waitFor(() => expect(screen.getByText("Reconnecting to Den…")).toBeTruthy());
    const stop = () => screen.getByRole("button", { name: "Stop casting to Den" }) as HTMLButtonElement;
    expect(stop().disabled).toBe(false);

    phase("stopping");
    await waitFor(() => expect(screen.getByText("Stopping playback on Den…")).toBeTruthy());
    expect(stop().disabled).toBe(true);

    phase("idle");
    await waitFor(() => expect(view.container.querySelector(".cast-strip")).toBeNull());
  });

  // T68: the engine reports a cast as buffering until the device plays; the PC's
  // "waiting for network…" said the wrong thing there.
  it("says the device is starting beside the time", () => {
    const { view } = setup({ cast: CAST, buffering: true });
    expect(view.container.querySelector(".buffering")?.textContent?.trim()).toBe("Starting on Den…");
    expect(screen.queryByText("waiting for network…")).toBeNull();
    // The chip keeps the device's name; the sentence is said once, beside the time.
    expect(view.container.querySelector(".cast-strip .text")?.textContent?.trim()).toBe("Den");
  });

  it("says the device is buffering once it has played the track", () => {
    castStart.observe(fakePlayer({ cast: CAST }).state);
    const { view } = setup({ cast: CAST, buffering: true });
    expect(view.container.querySelector(".buffering")?.textContent?.trim()).toBe("Buffering on Den…");
  });

  it("keeps the network line on the PC", () => {
    const { view } = setup({ buffering: true });
    expect(view.container.querySelector(".buffering")?.textContent?.trim()).toBe("waiting for network…");
  });

  it("has no chip and no mark while the PC plays", () => {
    const { view } = setup({ current: queueItem(2) });
    expect(view.container.querySelector(".cast-strip")).toBeNull();
    expect(plate(view.container).classList.contains("casting")).toBe(false);
  });
});
