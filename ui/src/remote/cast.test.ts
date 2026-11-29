// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RemoteCastDevice, RemoteState } from "../lib/api";
import { CAST_CHECK_MS, RemoteActions } from "./actions.svelte";
import { remoteApi, type RemoteApi } from "./api";
import MiniBar from "./components/MiniBar.svelte";
import Sheet from "./components/Sheet.svelte";
import { REMOTE_KEY } from "./context";
import NowPlaying from "./pages/NowPlaying.svelte";
import { RemoteError, type Call } from "./rpc";
import { RemoteStore } from "./store.svelte";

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
  const context = new Map<unknown, unknown>([[REMOTE_KEY, { api: full, store, actions }]]);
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

afterEach(cleanup);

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

  it("is offered when the PC lists a device", async () => {
    const { store, context, api } = setup();
    store.applyState(remoteState(), true);
    render(NowPlaying, { context });
    await waitFor(() => expect(playOn()).toBeTruthy());
    // Later state events do not make the PC browse again.
    store.applyState(remoteState({ playing: false }), false);
    await sleep();
    expect(api.castDevices).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["the list is empty (none known, or devices off)", vi.fn(async () => [])],
    [
      "the PC refuses",
      vi.fn(async () => {
        throw new RemoteError("forbidden", "devices off", 403);
      }),
    ],
  ])("is hidden when %s", async (_why, castDevices) => {
    const { store, context } = setup({ castDevices });
    store.applyState(remoteState(), true);
    render(NowPlaying, { context });
    await waitFor(() => expect(castDevices).toHaveBeenCalled());
    await sleep();
    expect(playOn()).toBeNull();
  });

  it("reuses a recent answer and asks again when it is old", async () => {
    const { actions, api } = setup();
    await actions.checkCast(false, 1000);
    await actions.checkCast(false, 1000 + CAST_CHECK_MS - 1);
    expect(api.castDevices).toHaveBeenCalledTimes(1);
    await actions.checkCast(false, 1000 + CAST_CHECK_MS);
    expect(api.castDevices).toHaveBeenCalledTimes(2);
  });

  it("lists the known devices as looking, then found or not, and casts to a found one", async () => {
    let answer: (devices: RemoteCastDevice[]) => void = () => {};
    const castDevices = vi
      .fn<() => Promise<RemoteCastDevice[]>>()
      .mockResolvedValueOnce(DEVICES)
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    const { store, context, actions, api } = setup({ castDevices });
    store.applyState(remoteState(), true);
    render(NowPlaying, { context });
    render(Sheet, { context });
    await waitFor(() => expect(playOn()).toBeTruthy());

    await fireEvent.click(playOn()!);
    expect(screen.getByRole("dialog", { name: "Play on" })).toBeTruthy();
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
    ["already_casting", "Stop the current cast first."],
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
  it("names the device and stops it, with no Play on and no browse", async () => {
    const { store, context, api } = setup();
    store.applyState(remoteState({ castDevice: "Den" }), true);
    render(NowPlaying, { context });
    expect(screen.getByText("Playing on Den")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Play on" })).toBeNull();
    expect(api.castDevices).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Stop playback on Den" }));
    expect(api.stopCast).toHaveBeenCalledTimes(1);

    store.applyState(remoteState({ castDevice: null }), false);
    await waitFor(() => expect(screen.queryByText("Playing on Den")).toBeNull());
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

  it("shows the device on the mini bar in the artist's place", () => {
    const { store, context } = setup();
    store.applyState(remoteState({ castDevice: "Den" }), true);
    render(MiniBar, { context });
    expect(screen.getByText("Playing on Den")).toBeTruthy();
    expect(screen.queryByText("A")).toBeNull();
  });

  it("words a cast's playback error and offers no retry, which would play on the PC", async () => {
    const { store, context } = setup();
    store.applyState(remoteState({ playing: false }), true);
    render(NowPlaying, { context });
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
