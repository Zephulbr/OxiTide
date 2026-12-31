// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteOutput, SleepTimerDto } from "../lib/api";
import type { RemoteApi } from "./api";
import Sheet from "./components/Sheet.svelte";
import { noStandIns, openPlayer, playing, standInForLayout } from "./playerFixture";
import { RemoteError } from "./rpc";

/// Where it plays (RM2-D27) and the sleep timer (RM2-D28): the player's two keys, and the sheets behind them.

const output = (id: string, name: string | null, patch: Partial<RemoteOutput> = {}): RemoteOutput => ({
  id,
  name,
  now: null,
  kind: "unknown",
  icon: "",
  selected: false,
  exclusive: false,
  connected: true,
  ...patch,
});
const OUTPUTS = [
  output("", null, { selected: true, now: "Speakers (Realtek)" }),
  output("dac", "USB DAC", { exclusive: true }),
  output("phones", "Headphones", { connected: false }),
];

function open(api: Partial<RemoteApi> = {}, patch = {}) {
  const outputs = vi.fn(async () => OUTPUTS);
  const setOutput = vi.fn(async (_id: string, _fullVolume: boolean) => {});
  const player = openPlayer(patch, { outputs, setOutput, ...api });
  render(Sheet, { context: player.context });
  return { ...player, outputs, setOutput };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;
const where = () => button(/^Where it plays/);
const sheet = () => within(screen.getByRole("dialog"));

beforeEach(standInForLayout);
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  noStandIns();
});

describe("where it plays", () => {
  it("is on the player's top, with the quality under it, and asks the PC for nothing yet", () => {
    const { outputs } = open({}, { output: { name: "USB DAC", exclusive: true }, bitPerfect: true });
    expect(where().getAttribute("aria-label")).toBe("Where it plays: USB DAC");
    expect(document.getElementById(where().getAttribute("aria-describedby")!)!.textContent).toContain("BIT-PERFECT");
    expect(outputs).not.toHaveBeenCalled();
  });

  it.each([
    ["the system's default", { output: { name: null, exclusive: false } }],
    ["an older PC that does not say", {}],
  ])("says so for %s", (_what, patch) => {
    open({}, patch);
    expect(where().getAttribute("aria-label")).toBe("Where it plays: System default");
  });

  it("lists the PC's outputs with what is set for each, and marks the one in use", async () => {
    open();
    await fireEvent.click(where());
    const one = await screen.findByRole("button", { name: /^System default/ });
    expect([one.getAttribute("aria-pressed"), one.textContent]).toEqual(["true", expect.stringContaining("Speakers (Realtek)")]);
    expect(button(/^USB DAC/).textContent).toContain("Exclusive");
    expect(button(/^Headphones/).textContent).toContain("Not connected");
    expect(sheet().getByText("On the PC")).toBeTruthy();
    expect(sheet().queryByText("TIDAL Connect")).toBeNull();
  });

  it("picks one, and does nothing for the one in use", async () => {
    const { setOutput } = open();
    await fireEvent.click(where());
    await fireEvent.click(await screen.findByRole("button", { name: /^System default/ }));
    expect(setOutput).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    await fireEvent.click(where());
    await fireEvent.click(button(/^USB DAC/));
    expect(setOutput.mock.calls).toEqual([["dac", false]]);
  });

  it("asks before an output that would be louder, and goes there only after a yes", async () => {
    const setOutput = vi
      .fn()
      .mockRejectedValueOnce(new RemoteError("louder", "asks first"))
      .mockResolvedValue(undefined);
    const { api } = open({ setOutput });
    await fireEvent.click(where());
    await fireEvent.click(await screen.findByRole("button", { name: /^USB DAC/ }));
    const question = await screen.findByRole("dialog", { name: "Play at full volume?" });
    expect(question.textContent).toContain("USB DAC always plays at 100%");
    expect(setOutput.mock.calls).toEqual([["dac", false]]);
    await fireEvent.click(button("Cancel"));
    expect(setOutput).toHaveBeenCalledTimes(1);

    setOutput.mockRejectedValueOnce(new RemoteError("louder", "asks first"));
    await fireEvent.click(where());
    await fireEvent.click(button(/^USB DAC/));
    await fireEvent.click(await screen.findByRole("button", { name: "Play at 100%" }));
    expect(setOutput.mock.calls[2]).toEqual(["dac", true]);
    expect(api.setVolume).not.toHaveBeenCalled();
  });

  it.each([
    ["forbidden", "That output isn't there any more."],
    ["failed", "Couldn't switch to USB DAC."],
  ])("words the %s refusal", async (code, text) => {
    const { actions } = open({ setOutput: vi.fn().mockRejectedValue(new RemoteError(code, "0x88890004")) });
    await fireEvent.click(where());
    await fireEvent.click(await screen.findByRole("button", { name: /^USB DAC/ }));
    await waitFor(() => expect(actions.toast).toBe(text));
  });

  it("brings the music back from a TIDAL Connect player to the output that was in use", async () => {
    const patch = { castDevice: "Den", castAvailable: true };
    const { setOutput } = open({ castDevices: vi.fn(async () => [{ id: "den", name: "Den", found: true }]) }, patch);
    await fireEvent.click(where());
    const pc = await screen.findByRole("button", { name: /^System default/ });
    expect(pc.getAttribute("aria-pressed")).toBe("false");
    expect((await screen.findByRole("button", { name: "Den" })).getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(pc);
    expect(setOutput.mock.calls).toEqual([["", false]]);
  });

  it("closes with the reason when an older PC does not know the question", async () => {
    const { actions } = open({ outputs: vi.fn().mockRejectedValue(new Error("Request failed")) });
    await fireEvent.click(where());
    await waitFor(() => expect(actions.sheet).toBeNull());
    expect(actions.toast).toBe("Request failed");
  });
});

describe("the sleep timer", () => {
  const moon = () => button("Sleep timer");
  const says = () => document.getElementById(moon().getAttribute("aria-describedby")!)!.textContent;
  const timer = (mode: SleepTimerDto["mode"], minutes: number | null = null, leftMs: number | null = null) => ({
    sleep: { mode, minutes, leftMs },
  });

  it("is one tap away, and set by the choice", async () => {
    const { api } = open();
    expect(says()).toBe("");
    await fireEvent.click(moon());
    await fireEvent.click(button("30 minutes"));
    await fireEvent.click(moon());
    await fireEvent.click(button("End of current track"));
    expect(vi.mocked(api.setSleepTimer).mock.calls).toEqual([[{ minutes: 30 }], [{ endOfTrack: true }]]);
    await fireEvent.click(moon());
    expect(screen.queryByRole("button", { name: "Turn off" })).toBeNull();
  });

  it("counts down on the moon while it can be seen, from what the PC said", async () => {
    vi.useFakeTimers();
    const { store } = open({}, timer("duration", 15, 15 * 60_000));
    await vi.advanceTimersByTimeAsync(0);
    expect(moon().textContent!.trim()).toBe("15:00");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(moon().textContent!.trim()).toBe("14:00");
    expect(says()).toBe("Stops in 14:00");
    // Another state, a track later: the PC says what is left again.
    store.applyState(playing({ queueLen: 3, ...timer("duration", 15, 5 * 60_000) }), false);
    await vi.advanceTimersByTimeAsync(1000);
    expect(moon().textContent!.trim()).toBe("4:59");
  });

  it("shows which one runs, and turns it off", async () => {
    const { api } = open({}, timer("duration", 30, 90_000));
    await fireEvent.click(moon());
    expect(button("30 minutes").getAttribute("aria-pressed")).toBe("true");
    expect(button("15 minutes").getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByRole("dialog").textContent).toContain("Stops in 1:30");
    await fireEvent.click(button("Turn off"));
    expect(vi.mocked(api.setSleepTimer).mock.calls).toEqual([[{}]]);
  });

  it("waits for the end of the track without a time", async () => {
    open({}, timer("endOfTrack"));
    expect(moon().textContent!.trim()).toBe("");
    expect(says()).toBe("Stops after this track");
    await fireEvent.click(moon());
    expect(button("End of current track").getAttribute("aria-pressed")).toBe("true");
  });

  it("fades out at once, while something plays", async () => {
    const { api, store } = open({}, { playing: true });
    await fireEvent.click(moon());
    await fireEvent.click(button("Fade out now"));
    expect(api.fadeAndPause).toHaveBeenCalledOnce();
    store.applyState(playing({ playing: false }), false);
    await fireEvent.click(moon());
    expect(button("Fade out now").disabled).toBe(true);
  });
});
