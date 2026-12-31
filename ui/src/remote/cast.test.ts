// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteCastDevice, RemoteState } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import { remoteApi, type RemoteApi } from "./api";
import Player from "./components/Player.svelte";
import Sheet from "./components/Sheet.svelte";
import SmallPlayer from "./components/SmallPlayer.svelte";
import { FRAME_KEY, REMOTE_KEY } from "./context";
import { noStandIns, openFrame, standInForLayout } from "./playerFixture";
import { RemoteError, type Call } from "./rpc";
import { RemoteStore } from "./store.svelte";

const PLAYER = { near: true, onsettle: () => {} };

const DEVICES: RemoteCastDevice[] = [
  { id: "txt-den", name: "Den", found: true },
  { id: "txt-attic", name: "Attic", found: false },
];

function setup(api: Partial<RemoteApi> = {}) {
  const full = {
    getTrack: vi.fn(async () => ({ artists: [] })),
    getFavoriteIds: vi.fn(async () => ({ tracks: [], albums: [], artists: [] })),
    castDevices: vi.fn(async () => DEVICES),
    castTo: vi.fn(async () => {}),
    stopCast: vi.fn(async () => {}),
    ...api,
  } as unknown as RemoteApi;
  const store = new RemoteStore({
    call: async () => {
      throw new Error("no rpc in tests");
    },
  });
  const actions = new RemoteActions(full);
  const context = new Map<unknown, unknown>([
    [REMOTE_KEY, { api: full, store, actions }],
    [FRAME_KEY, openFrame()],
  ]);
  return { api: full, store, actions, context };
}

function remoteState(patch: Partial<RemoteState> = {}): RemoteState {
  return {
    loggedIn: true,
    playing: true,
    buffering: false,
    current: { trackId: "tidal:1", title: "One", artist: "A", album: "B", cover: null, durationSecs: 200 },
    currentIndex: 0,
    positionMs: 1000,
    durationMs: 200_000,
    volume: 0.5,
    shuffle: false,
    repeat: "off",
    queueLen: 1,
    queueRev: 0,
    stream: null,
    bitPerfect: false,
    dspStages: [],
    castDevice: null,
    ...patch,
  };
}

const sleep = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms));

beforeEach(standInForLayout);
afterEach(() => {
  cleanup();
  noStandIns();
});

describe("the phone's cast commands", () => {
  it("send the allowlisted methods with camelCase params", async () => {
    const calls: unknown[][] = [];
    const api = remoteApi((async (...args: unknown[]) => void calls.push(args)) as Call);
    await api.castDevices();
    await api.castTo("txt-den");
    await api.stopCast();
    expect(calls).toEqual([
      ["remote_cast_devices"],
      ["remote_cast_to", { deviceId: "txt-den" }],
      ["remote_stop_cast"],
    ]);
  });
});

describe("Play on", () => {
  const playOn = () => screen.queryByRole("button", { name: "Play on" });

  it("is offered from the PC's state, with no browse until it is opened", async () => {
    const { store, context, api } = setup();
    store.applyState(remoteState({ castAvailable: true }), true);
    render(Player, { props: PLAYER, context });
    await waitFor(() => expect(playOn()).toBeTruthy());
    store.applyState(remoteState({ castAvailable: true, playing: false }), false);
    await sleep();
    expect(api.castDevices).not.toHaveBeenCalled();
  });

  it.each([
    ["the PC has none to offer", { castAvailable: false }],
    ["an older PC does not say", {}],
  ])("is hidden when %s", async (_why, patch) => {
    const { store, context, api } = setup();
    store.applyState(remoteState(patch), true);
    render(Player, { props: PLAYER, context });
    await sleep();
    expect(playOn()).toBeNull();
    expect(api.castDevices).not.toHaveBeenCalled();
  });

  it("closes with a line when the PC refuses or lists none", async () => {
    const { actions } = setup({
      castDevices: vi.fn(async () => {
        throw new RemoteError("forbidden", "devices off", 403);
      }),
    });
    await actions.playOn();
    expect(actions.sheet).toBeNull();
    expect(actions.toast).not.toBe("");
  });

  it("lists the known devices as looking, then found or not, and casts to a found one", async () => {
    let answer: (devices: RemoteCastDevice[]) => void = () => {};
    const castDevices = vi
      .fn<() => Promise<RemoteCastDevice[]>>()
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)))
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    const { store, context, actions, api } = setup({ castDevices });
    store.applyState(remoteState({ castAvailable: true }), true);
    render(Player, { props: PLAYER, context });
    render(Sheet, { context });
    await waitFor(() => expect(playOn()).toBeTruthy());

    // The first time, no names are known yet: one row while the PC looks.
    await fireEvent.click(playOn()!);
    expect(screen.getByRole("dialog", { name: "Play on" })).toBeTruthy();
    expect(screen.getAllByText("Looking…")).toHaveLength(1);
    answer(DEVICES);
    await waitFor(() => expect(screen.getByText("Available")).toBeTruthy());
    actions.sheet = null;

    // Later, the last answer's names show while it looks again.
    await fireEvent.click(playOn()!);
    expect(screen.getAllByText("Looking…")).toHaveLength(2);
    const choice = (name: RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;
    expect(choice(/^Den/).disabled).toBe(true);

    answer(DEVICES);
    await waitFor(() => expect(screen.getByText("Available")).toBeTruthy());
    expect(screen.getByText("Not found")).toBeTruthy();
    expect(choice(/^Attic/).disabled).toBe(true);
    await fireEvent.click(choice(/^Den/));
    expect(api.castTo).toHaveBeenCalledWith("txt-den");
    expect(actions.sheet).toBeNull();
    expect(actions.toast).toBe("Connecting to Den…");
  });

  it("does not reopen a sheet closed while the PC was looking", async () => {
    let answer: (devices: RemoteCastDevice[]) => void = () => {};
    const { actions } = setup({
      castDevices: vi.fn(() => new Promise<RemoteCastDevice[]>((resolve) => (answer = resolve))),
    });
    const opening = actions.playOn();
    actions.sheet = null;
    answer(DEVICES);
    await opening;
    expect(actions.sheet).toBeNull();
  });

  it.each([
    ["forbidden", "From the phone you can cast only to devices you have cast to from the computer."],
    ["not_found", "Den didn't answer. Check that it is on."],
    ["already_casting", "Another cast is still starting. Try again in a moment."],
    ["failed", "Couldn't cast to Den."],
  ])("words the %s error from its code", async (code, text) => {
    const { actions } = setup({
      castTo: vi.fn(async () => {
        throw new RemoteError(code, "session 4411 refused");
      }),
    });
    await actions.castTo({ id: "txt-den", name: "Den" });
    expect(actions.toast).toBe(text);
  });
});

describe("the phone while the PC casts", () => {
  it("names the device and stops it, with no browse until Play on opens", async () => {
    const { store, context, api } = setup();
    store.applyState(remoteState({ castDevice: "Den", castAvailable: true }), true);
    render(Player, { props: PLAYER, context });
    expect(screen.getByText("Playing on Den")).toBeTruthy();
    expect(api.castDevices).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Stop playback on Den" }));
    expect(api.stopCast).toHaveBeenCalledTimes(1);

    store.applyState(remoteState({ castDevice: null }), false);
    await waitFor(() => expect(screen.queryByText("Playing on Den")).toBeNull());
  });

  // T66: another device takes playback over, with no Stop first.
  it("offers Play on with the other known devices, and casts to one", async () => {
    const both: RemoteCastDevice[] = [
      { id: "txt-den", name: "Den", found: true },
      { id: "txt-attic", name: "Attic", found: true },
    ];
    const { store, context, actions, api } = setup({ castDevices: vi.fn(async () => both) });
    store.applyState(remoteState({ castDevice: "Den", castAvailable: true }), true);
    render(Player, { props: PLAYER, context });
    render(Sheet, { context });
    const playOn = await waitFor(() => screen.getByRole("button", { name: "Play on" }));
    await fireEvent.click(playOn);
    await waitFor(() => expect(screen.getByText("Available")).toBeTruthy());
    const sheet = screen.getByRole("dialog", { name: "Play on" });
    expect(sheet.textContent).toContain("Attic");
    expect(sheet.textContent).not.toContain("Den");
    await fireEvent.click(screen.getByRole("button", { name: /^Attic/ }));
    expect(api.castTo).toHaveBeenCalledWith("txt-attic");
    expect(actions.toast).toBe("Connecting to Attic…");
  });

  it("says so when the device playing is the only one known", async () => {
    const { actions } = setup({ castDevices: vi.fn(async () => [{ id: "txt-den", name: "Den", found: true }]) });
    await actions.playOn("Den");
    expect(actions.sheet).toBeNull();
    expect(actions.toast).toBe("No other devices to play on.");
  });

  it("words the device ending the cast to fit a stop on it and another app", async () => {
    const { store, context } = setup();
    store.applyState(remoteState({ playing: false }), true);
    render(Player, { props: PLAYER, context });
    store.handle("error", JSON.stringify({ code: "cast_device_ended", message: "Den: device_ended" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "Casting ended on the device. Playback is paused on the computer.",
      ),
    );
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });

  it("says when the stop fails", async () => {
    const { actions } = setup({
      stopCast: vi.fn(async () => {
        throw new Error("no");
      }),
    });
    await actions.stopCast();
    expect(actions.toast).toBe("Couldn't stop playback on the device.");
  });

  it("shows the device on the small player in the artist's place", () => {
    const { store, context } = setup();
    store.applyState(remoteState({ castDevice: "Den" }), true);
    const props = { track: store.state!.current!, onnear: () => {}, onsettle: () => {} };
    render(SmallPlayer, { props, context });
    expect(screen.getByText("Playing on Den")).toBeTruthy();
    expect(screen.queryByText("A")).toBeNull();
  });

  it("words a cast's playback error and offers no retry, which would play on the PC", async () => {
    const { store, context } = setup();
    store.applyState(remoteState({ playing: false }), true);
    render(Player, { props: PLAYER, context });
    store.handle("error", JSON.stringify({ code: "cast_lost", message: "socket closed" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "Lost the connection to the device. Playback is paused on the computer.",
      ),
    );
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    store.handle("error", JSON.stringify({ code: "playback", message: "bad stream" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy());
    expect(screen.getByRole("alert").textContent).toContain("bad stream");
  });
});
