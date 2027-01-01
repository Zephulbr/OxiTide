import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Remote } from "./context";
import { went } from "./skips";
import { Volume } from "./volume.svelte";
import { canTurn, isTurn, keyPlace, linePath, onCover, Turn } from "./volumeTurn";
import { LINE_Y, settling, timeAt, wavePath, waveY } from "./wave";

/// The arithmetic of the player: a turn, the volume it makes, the seek line, and which way the cover rolls.

const SIZE = 324;
/// A place `arm` from the cover's middle, `angle` degrees from the top, clockwise.
const at = (angle: number, arm = SIZE / 2): [number, number] => {
  const a = (angle * Math.PI) / 180;
  return [Math.sin(a) * arm, -Math.cos(a) * arm];
};
function turned(angles: number[], arm?: number) {
  const turn = new Turn(SIZE, ...at(angles[0], arm));
  return angles.slice(1).reduce((sum, angle) => sum + turn.to(...at(angle, arm)), 0);
}

describe("a turn", () => {
  it("adds clockwise and takes away the other way, wherever it begins", () => {
    for (const from of [0, 100, 180, 260]) {
      expect(turned([from, from + 20])).toBeCloseTo(0.2815, 3);
      expect(turned([from, from - 20])).toBeCloseTo(-0.2815, 3);
    }
  });

  it("does not jump past the top or past the bottom", () => {
    expect(turned([340, 350, 0, 10, 20])).toBeCloseTo(turned([0, 40]), 5);
    expect(turned([160, 175, 190, 200])).toBeCloseTo(turned([0, 40]), 5);
  });

  it("counts the way the finger goes, and no more from far outside", () => {
    expect(turned([0, 20], SIZE * 0.4)).toBeLessThan(turned([0, 20], SIZE * 0.5));
    expect(turned([0, 20], SIZE * 0.6)).toBeCloseTo(turned([0, 20], SIZE), 5);
  });

  it("starts on the outer part of the cover, or just beside it", () => {
    expect(canTurn(...at(90, SIZE * 0.29), SIZE, false)).toBe(false);
    expect(canTurn(...at(90, SIZE * 0.31), SIZE, false)).toBe(true);
    expect(canTurn(...at(90, SIZE / 2 + 23), SIZE, false)).toBe(true);
    expect(canTurn(...at(90, SIZE / 2 + 25), SIZE, false)).toBe(false);
    // The corner of a sleeve is on it; that of a record's box is not.
    expect(canTurn(SIZE / 2 - 2, SIZE / 2 - 2, SIZE, true)).toBe(true);
    expect(canTurn(SIZE / 2 - 2, SIZE / 2 - 2, SIZE, false)).toBe(false);
    expect([onCover(150, 150, SIZE, true), onCover(150, 150, SIZE, false)]).toEqual([true, false]);
  });

  it("goes round, not in or out, and not quickly", () => {
    const [x, y] = at(90, SIZE * 0.45);
    expect(isTurn(x, y, 0, 9, 40, false)).toBe(true);
    expect(isTurn(x, y, 9, 0, 40, false)).toBe(false);
    expect(isTurn(x, y, -7, 7, 40, false)).toBe(true);
    // A quick swipe across the top is one, unless the line is there to say what is meant.
    const [tx, ty] = at(0, SIZE * 0.45);
    expect(isTurn(tx, ty, 12, 0, 16, false)).toBe(false);
    expect(isTurn(tx, ty, 12, 0, 16, true)).toBe(true);
    expect(isTurn(0, 0, 9, 0, 40, true)).toBe(false);
  });
});

describe("the line round the cover", () => {
  it("is open at the bottom, and even to both sides", () => {
    for (const square of [false, true]) {
      const numbers = [...linePath(SIZE, square).matchAll(/M(-?[\d.]+) (-?[\d.]+)/g)][0];
      expect(Number(numbers[1])).toBeLessThan(-100);
      expect(Number(numbers[2])).toBeGreaterThan(100);
      // − and + are in the gap, on the cover's lower edge.
      const { x, y } = keyPlace(SIZE, square);
      expect(x).toBeGreaterThan(80);
      expect(y).toBeGreaterThan(Number(numbers[2]));
    }
    expect(linePath(SIZE, false)).toMatch(/A170 170 0 1 1 120\.21 120\.21$/);
    expect(linePath(SIZE, true)).toMatch(/V129$/);
  });
});

describe("the seek line", () => {
  it("is flat without a finger, and held at its ends under one", () => {
    expect(wavePath(300, 150, 0)).toBe(`M0 ${LINE_Y}H300`);
    expect(waveY(0, 10, 1, 300)).toBe(LINE_Y);
    expect(waveY(300, 290, 1, 300)).toBe(LINE_Y);
    expect(waveY(150, 150, 1, 300)).toBe(LINE_Y - 15);
  });

  it("ripples evenly to both sides, and less further off", () => {
    for (const d of [10, 31, 62]) expect(waveY(150 - d, 150, 1, 300)).toBeCloseTo(waveY(150 + d, 150, 1, 300), 6);
    expect(Math.abs(waveY(270, 150, 1, 300) - LINE_Y)).toBeLessThan(0.5);
  });

  it("settles flat", () => {
    expect(settling(0)).toBe(1);
    expect(settling(1)).toBeCloseTo(0, 6);
    expect(settling(0.25)).toBeLessThan(0);
  });

  it("knows the time under a finger, and nothing outside the track", () => {
    expect(timeAt(150, 300, 200_000)).toBe(100_000);
    expect(timeAt(-20, 300, 200_000)).toBe(0);
    expect(timeAt(400, 300, 200_000)).toBe(200_000);
    expect(timeAt(10, 0, 200_000)).toBe(0);
  });
});

describe("which way the queue went", () => {
  const now = (currentIndex: number | null, repeat: "off" | "all" | "one" = "off", queueLen = 5) => ({ currentIndex, repeat, queueLen });

  it("is on for the next one and round the end, back for one before it", () => {
    expect(went(1, now(2))).toBe(1);
    expect(went(1, now(4))).toBe(1);
    expect(went(3, now(1))).toBe(-1);
    expect(went(4, now(0, "all"))).toBe(1);
    expect(went(null, now(2))).toBe(1);
    expect(went(2, now(null))).toBe(1);
    expect(went(2, null)).toBe(1);
  });

  it("is back from the last to the first where nothing repeats, and open with two that do", () => {
    expect(went(4, now(0))).toBe(-1);
    expect(went(1, now(0, "one", 2))).toBe(-1);
    expect(went(1, now(0, "all", 2))).toBe(0);
  });
});

describe("the volume it makes", () => {
  function setup(volume = 0.5, volumeFixed = false) {
    const state = { volume, volumeFixed };
    const setVolume = vi.fn(async (_level: number) => {});
    const notify = vi.fn();
    const fail = vi.fn();
    const store = { state, noteVolume: (level: number) => void (state.volume = level) };
    const it = new Volume({ store, api: { setVolume }, actions: { notify, fail } } as unknown as Remote);
    return { it, state, setVolume, notify, fail, sent: () => setVolume.mock.calls.map(([level]) => level) };
  }
  beforeEach(() => void vi.useFakeTimers({ now: 10_000 }));
  afterEach(() => void vi.useRealTimers());

  it("tells the PC every 120 ms while a finger turns, and always the end", () => {
    const { it, sent } = setup();
    for (let i = 1; i <= 20; i += 1) {
      it.set(0.5 + i / 100, false);
      vi.advanceTimersByTime(16);
    }
    expect(sent()).toHaveLength(3);
    it.set(0.7);
    expect(sent().pop()).toBe(0.7);
  });

  it("does not go back while the PC still says the one before", async () => {
    const { it, state } = setup();
    it.set(0.8, false);
    state.volume = 0.5;
    expect(it.level).toBe(0.8);
    it.set(0.9);
    await vi.advanceTimersByTimeAsync(0);
    state.volume = 0.88;
    expect(it.percent).toBe(88);
  });

  it("says when the PC refuses", async () => {
    const { it, setVolume, fail } = setup();
    setVolume.mockRejectedValueOnce(new Error("no"));
    it.set(0.6);
    await vi.advanceTimersByTimeAsync(0);
    expect(fail).toHaveBeenCalledOnce();
  });

  it("mutes, and comes back to where it was", () => {
    const { it, sent } = setup(0.3);
    it.mute();
    it.mute();
    expect(sent()).toEqual([0, 0.3]);
    // Turned off elsewhere: there is nothing to come back to.
    const other = setup(0);
    other.it.mute();
    expect(other.sent()).toEqual([0.5]);
  });

  it("shows itself for a moment, or until it is told", () => {
    const { it } = setup();
    it.show(1000, true);
    expect([it.line, it.keys]).toEqual([true, true]);
    vi.advanceTimersByTime(999);
    it.show();
    vi.advanceTimersByTime(60_000);
    expect([it.line, it.keys]).toEqual([true, false]);
    it.hide();
    expect(it.line).toBe(false);
  });

  it("is 100 and stays there when it is fixed", () => {
    const { it, sent, notify } = setup(0.2, true);
    expect(it.percent).toBe(100);
    it.set(0.5);
    expect(sent()).toEqual([]);
    expect(notify).toHaveBeenCalledOnce();
  });
});
