import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CastNoticeCode, CastStatusDto } from "./api";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

import { CAST_BROWSE_MS, createCast, type Cast } from "./cast.svelte";
import { castErrorCode } from "./castText";
import { createCastBackend, type CastBackend } from "./test/castBackend";

const DEN = { id: "txt-den", name: "Den" };
const KITCHEN = { id: "txt-kitchen", name: "Kitchen" };
const status = (patch: Partial<CastStatusDto>): CastStatusDto => ({
  phase: "casting",
  device: DEN,
  notice: null,
  reattach_offer: null,
  ...patch,
});
const found = (device: { id: string; name: string }) => ({ ...device, model: null });

let backend: CastBackend;
let cast: Cast;
const toasts = { show: vi.fn((_message: string, _options?: object) => 1) };

/// Lets the store's promise chains run.
async function settle() {
  for (let i = 0; i < 20; i++) await Promise.resolve();
}

beforeEach(() => {
  backend = createCastBackend();
  mocks.invoke.mockImplementation(backend.invoke);
  mocks.listen.mockImplementation(backend.listen);
  cast = createCast({ listen: backend.listen as never });
  cast.connect({ toasts });
});

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("the cast's start and status", () => {
  it("listens before it reads, then shows the status a reload finds", async () => {
    backend.status = status({ phase: "reconnecting" });
    await cast.start();
    const order = backend.calls.map(([name]) => name);
    for (const event of ["cast_changed", "cast_reattach_offer", "cast_quit_ask"]) {
      expect(order.indexOf(`listen:${event}`)).toBeLessThan(order.indexOf("get_cast_status"));
    }
    expect(cast.view(undefined)).toEqual({ phase: "reconnecting", device: DEN });
    expect(cast.showDevices).toBe(true);
  });

  it("starts once", async () => {
    await cast.start();
    await cast.start();
    expect(backend.listening("cast_changed")).toBe(1);
  });

  it("keeps a newer event over a status read that answers late", async () => {
    let answer: (value: unknown) => void = () => {};
    backend.extra.get_cast_status = () => new Promise((resolve) => (answer = resolve));
    const started = cast.start();
    await settle();
    backend.emit("cast_changed", status({ phase: "casting" }));
    answer({ phase: "idle", device: null, notice: null });
    await started;
    expect(cast.view(undefined)?.phase).toBe("casting");
  });

  it("follows the phases, and the player's state before any status", async () => {
    expect(cast.view(undefined)).toBeNull();
    expect(cast.view({ device_id: "txt-den", device_name: "Den" })).toEqual({ phase: "casting", device: DEN });
    await cast.start();
    for (const phase of ["connecting", "casting", "reconnecting", "stopping"] as const) {
      backend.emit("cast_changed", status({ phase }));
      expect(cast.view(undefined)).toEqual({ phase, device: DEN });
    }
    backend.emit("cast_changed", status({ phase: "idle", device: null }));
    expect(cast.view(undefined)).toBeNull();
  });

  it("takes a reattach offer made before the page listened from the status read", async () => {
    backend.status = status({ phase: "idle", device: null, reattach_offer: "Den" });
    await cast.start();
    expect(cast.offer).toBe("Den");
    await cast.reattach(true);
    expect(backend.sent("cast_reattach")).toEqual([{ reconnect: true }]);
    expect(cast.offer).toBeNull();
  });

  it("does not repeat the notice a status read carries", async () => {
    backend.status = status({ notice: { code: "lost", device_name: "Den", count: null } });
    await cast.start();
    expect(toasts.show).not.toHaveBeenCalled();
  });
});

describe("notices", () => {
  const cases: [CastNoticeCode, string, "info" | "error"][] = [
    ["lost", "Lost connection to Den. Playback is paused on this computer.", "error"],
    ["certificate_rejected", "Den's certificate isn't from TIDAL. Playback is paused on this computer.", "error"],
    ["server_error", "Den couldn't reach TIDAL. Playback is paused on this computer.", "error"],
    ["signed_out", "TIDAL is signed out, so playback on Den ended.", "error"],
    ["load_failed", "Den couldn't load the queue. Playback is paused on this computer.", "error"],
    ["connect_changed", "TIDAL changed Connect, so playback on Den ended.", "error"],
    // T66: a stop on the device, or another app taking it over.
    ["device_ended", "Casting to Den ended on the device. Playback is paused on this computer.", "info"],
    ["not_responding", "Den didn't respond.", "info"],
    ["left_playing", "Den is still playing. It may stop after a while.", "info"],
  ];

  it.each(cases)("words %s as a toast", async (code, text, severity) => {
    await cast.start();
    backend.emit("cast_changed", status({ notice: { code, device_name: "Den", count: null } }));
    expect(toasts.show.mock.calls).toEqual([[text, { severity }]]);
  });

  it("counts the Local tracks left out, and says nothing for none", async () => {
    await cast.start();
    const skipped = (count: number | null) =>
      backend.emit("cast_changed", status({ notice: { code: "local_skipped", device_name: "Den", count } }));
    skipped(1);
    skipped(3);
    skipped(0);
    skipped(null);
    expect(toasts.show.mock.calls.map(([text]) => text)).toEqual([
      "1 Local track won't play on Den, which plays only TIDAL tracks.",
      "3 Local tracks won't play on Den, which plays only TIDAL tracks.",
    ]);
  });

  it("leaves a failure to the cast command that is waiting for it", async () => {
    await cast.start();
    backend.hang.add("cast_to");
    void cast.castTo(DEN);
    backend.emit("cast_changed", {
      phase: "idle",
      device: null,
      notice: { code: "certificate_rejected", device_name: "Den", count: null },
    });
    expect(toasts.show).not.toHaveBeenCalled();
  });
});

describe("casting", () => {
  it("shows the device as connecting until the command answers", async () => {
    let done: (value: unknown) => void = () => {};
    backend.extra.cast_to = () => new Promise((resolve) => (done = resolve));
    const casting = cast.castTo(DEN);
    expect(cast.view(undefined)).toEqual({ phase: "connecting", device: DEN });
    // A second press while one is out sends nothing.
    void cast.castTo(KITCHEN);
    expect(backend.sent("cast_to")).toEqual([{ deviceId: "txt-den" }]);
    done(null);
    await casting;
    expect(cast.view(undefined)).toBeNull();
    expect(toasts.show).not.toHaveBeenCalled();
    // A cast may have added the device to the known list.
    expect(backend.sent("get_known_cast_devices")).toHaveLength(1);
  });

  it.each([
    ["nothing_to_cast", "This queue has no TIDAL tracks to play on Den."],
    ["devices_off", "Turn on “Show Connect devices” in Settings to cast to Den."],
    ["signed_out", "Sign in to TIDAL to cast to Den."],
    ["not_found", "Den didn't answer. Check that it is on and on the same network."],
    ["certificate_rejected", "Den's certificate isn't from TIDAL, so nothing was sent to it."],
    ["already_casting", "Another cast is still starting. Try Den again in a moment."],
    ["connect_changed", "TIDAL changed Connect, so this version of OxiTide can't cast to Den."],
    ["failed", "Couldn't cast to Den."],
    ["something_new", "Couldn't cast to Den."],
  ])("words the %s error from its code, never its message", async (code, text) => {
    backend.fail.cast_to = `${code}: queue 9f0c said no`;
    await cast.castTo(DEN);
    expect(toasts.show.mock.calls).toEqual([[text, { severity: "error" }]]);
    expect(cast.view(undefined)).toBeNull();
  });

  it("reads a code from any failure", () => {
    expect(castErrorCode("not_found")).toBe("not_found");
    expect(castErrorCode(new Error("signed_out: gone"))).toBe("signed_out");
    expect(castErrorCode("toString: no")).toBe("failed");
    expect(castErrorCode("invalid args")).toBe("failed");
  });

  it("stops without leaving the device playing, and says when it cannot", async () => {
    await cast.stop("Den");
    expect(backend.sent("stop_cast")).toEqual([{ keepPlaying: false }]);
    expect(toasts.show).not.toHaveBeenCalled();
    backend.fail.stop_cast = "failed: no";
    await cast.stop("Den");
    expect(toasts.show).toHaveBeenCalledWith("Couldn't stop playback on Den.", { severity: "error" });
  });
});

describe("the prompts", () => {
  it.each([true, false])("answers a reattach offer (reconnect %s) once", async (reconnect) => {
    await cast.start();
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    expect(cast.offer).toBe("Den");
    await cast.reattach(reconnect);
    await cast.reattach(reconnect);
    expect(cast.offer).toBeNull();
    expect(backend.sent("cast_reattach")).toEqual([{ reconnect }]);
  });

  it("words a failed reconnect from its code, and a failed stop as a stop", async () => {
    await cast.start();
    backend.fail.cast_reattach = "not_found: gone";
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    await cast.reattach(true);
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    await cast.reattach(false);
    expect(toasts.show.mock.calls.map(([text]) => text)).toEqual([
      "Den didn't answer. Check that it is on and on the same network.",
      "Couldn't stop playback on Den.",
    ]);
  });

  it("brings the banner back when the backend kept the offer after a failure", async () => {
    await cast.start();
    backend.fail.cast_reattach = "not_found: gone";
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    backend.status = status({ phase: "idle", device: null, reattach_offer: "Den" });
    await cast.reattach(true);
    expect(cast.offer).toBe("Den");
    // Dropped by the backend: it stays closed.
    backend.status = status({ phase: "idle", device: null });
    await cast.reattach(true);
    expect(cast.offer).toBeNull();
  });

  it("drops the banner when a cast to the offered device starts", async () => {
    await cast.start();
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    backend.emit("cast_changed", status({ phase: "connecting", reattach_offer: "Den" }));
    expect(cast.offer).toBe("Den");
    backend.emit("cast_changed", status({ phase: "casting", reattach_offer: "Den" }));
    expect(cast.offer).toBe("Den");
    backend.emit("cast_changed", status({ phase: "casting" }));
    expect(cast.offer).toBeNull();
  });

  it.each([
    ["stop", false, false],
    ["leave", true, true],
    // Cancelling is never remembered.
    ["cancel", true, false],
  ] as const)("answers the quit question with %s", async (choice, ticked, remember) => {
    await cast.start();
    backend.emit("cast_quit_ask", { device_name: "Den" });
    expect(cast.quit).toBe("Den");
    const reads = backend.sent("get_connect_settings").length;
    await cast.answerQuit(choice, ticked);
    expect(cast.quit).toBeNull();
    expect(backend.sent("answer_cast_quit")).toEqual([{ choice, remember }]);
    // A remembered answer changes the setting the backend holds.
    expect(backend.sent("get_connect_settings")).toHaveLength(reads + (remember ? 1 : 0));
  });

  it("words a failed answer itself", async () => {
    await cast.start();
    backend.fail.answer_cast_quit = "failed: config is read-only";
    backend.emit("cast_quit_ask", { device_name: "Den" });
    await cast.answerQuit("leave", false);
    expect(toasts.show.mock.calls).toEqual([["Couldn't quit while casting to Den.", { severity: "error" }]]);
  });
});

describe("discovery", () => {
  it("listens, browses, follows the events and stops when the last picker closes", async () => {
    backend.known = [{ ...DEN, last_used: 1 }];
    const first = cast.openDiscovery();
    const second = cast.openDiscovery();
    expect(cast.browsing).toBe(true);
    await settle();
    const order = backend.calls.map(([name]) => name);
    expect(order.indexOf("listen:cast_devices_changed")).toBeLessThan(order.indexOf("get_cast_devices"));
    expect(backend.sent("get_cast_devices")).toHaveLength(1);
    expect(cast.known).toEqual([{ ...DEN, last_used: 1 }]);

    backend.emit("cast_devices_changed", [found(DEN)]);
    expect(cast.devices).toEqual([found(DEN)]);

    first();
    first();
    expect(backend.sent("stop_cast_discovery")).toEqual([]);
    second();
    await settle();
    expect(backend.sent("stop_cast_discovery")).toHaveLength(1);
    expect(backend.listening("cast_devices_changed")).toBe(0);
    expect(cast.browsing).toBe(false);
    expect(cast.devices).toEqual([]);
  });

  it("shows the list a joined browse answers with, unless an event beat it", async () => {
    backend.devices = [found(DEN)];
    const close = cast.openDiscovery();
    await settle();
    expect(cast.devices).toEqual([found(DEN)]);
    close();

    let answer: (value: unknown) => void = () => {};
    backend.extra.get_cast_devices = () => new Promise((resolve) => (answer = resolve));
    const again = cast.openDiscovery();
    await settle();
    backend.emit("cast_devices_changed", [found(KITCHEN)]);
    answer([]);
    await settle();
    expect(cast.devices).toEqual([found(KITCHEN)]);
    again();
  });

  it("ends the browse after its 5 seconds and searches again on request", async () => {
    vi.useFakeTimers();
    const close = cast.openDiscovery();
    await settle();
    vi.advanceTimersByTime(CAST_BROWSE_MS - 1);
    expect(cast.browsing).toBe(true);
    vi.advanceTimersByTime(1);
    expect(cast.browsing).toBe(false);
    void cast.searchAgain();
    await settle();
    expect(cast.browsing).toBe(true);
    expect(backend.sent("get_cast_devices")).toHaveLength(2);
    close();
  });

  it("opens nothing again for a picker joining a running browse", async () => {
    const first = cast.openDiscovery();
    await settle();
    const second = cast.openDiscovery();
    await settle();
    expect(backend.sent("get_cast_devices")).toHaveLength(1);
    first();
    second();
  });

  it("says when a browse cannot start", async () => {
    backend.fail.get_cast_devices = "no network";
    const close = cast.openDiscovery();
    await settle();
    expect(cast.browsing).toBe(false);
    expect(cast.browseFailed).toBe(true);
    close();
    expect(cast.browseFailed).toBe(false);
  });
});

describe("settings", () => {
  it("writes the whole object and puts it back when the write fails", async () => {
    backend.settings = { on_quit: "leave", show_devices: false, cast_log: true };
    await cast.saveSettings({ show_devices: true });
    expect(backend.sent("set_connect_settings")).toEqual([
      { settings: { on_quit: "leave", show_devices: true, cast_log: true } },
    ]);
    backend.fail.set_connect_settings = "read-only";
    await expect(cast.saveSettings({ show_devices: false })).rejects.toBe("read-only");
    expect(cast.showDevices).toBe(true);
  });
});
