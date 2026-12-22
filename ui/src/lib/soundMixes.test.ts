import { describe, expect, it } from "vitest";
import type { AnalysisStatus, LocalMixShelf, LocalSoundMixes } from "./api";
import { soundMixState } from "./soundMixes";

const FLOW: LocalMixShelf = { id: "flow:calm", kind: "flow", parts: { band: "calm" }, track_count: 30, covers: [], artists: [] };

const sound = (patch: Partial<LocalSoundMixes> = {}): LocalSoundMixes => ({
  shelves: [],
  analysed: 3,
  needed: 7,
  ...patch,
});

/// A library of ten with nothing left to analyse: five analysed, five failed.
const status = (patch: Partial<AnalysisStatus> = {}): AnalysisStatus => ({
  analysed: 5,
  failed: 5,
  total: 10,
  away: 0,
  missing: 0,
  running: false,
  paused_reason: null,
  ...patch,
});

describe("where the mixes by sound go", () => {
  const row = (patch: Partial<AnalysisStatus>, analysed = 5) => soundMixState(sound({ analysed }), true, status(patch));

  it("has the mixes once there are any, whatever the setting", () => {
    for (const on of [true, false, null]) {
      expect(soundMixState(sound({ shelves: [FLOW] }), on, null)).toEqual({ kind: "mixes", shelves: [FLOW] });
    }
  });

  it("counts up while the library is analysed, with the backend's numbers", () => {
    expect(soundMixState(sound(), true, null)).toEqual({ kind: "analysing", analysed: 3, needed: 7 });
  });

  it("offers the setting when Analyse library is off, whatever the progress says", () => {
    expect(soundMixState(sound(), false, null)).toEqual({ kind: "off" });
    expect(soundMixState(sound(), false, status())).toEqual({ kind: "off" });
  });

  it("says what they need once nothing is left to analyse and the library is under it", () => {
    expect(row({})).toEqual({ kind: "unreachable", analysed: 5, needed: 7 });
    // The status is the newer read: a cached sound answer may still count fewer.
    expect(row({}, 2)).toEqual({ kind: "unreachable", analysed: 5, needed: 7 });
    // Every try failed.
    expect(row({ analysed: 0, failed: 10 }, 0)).toEqual({ kind: "unreachable", analysed: 0, needed: 7 });
    // A finished library says so whatever else holds the job back.
    expect(row({ paused_reason: "battery" })?.kind).toBe("unreachable");
    // Deleted files (gone from a connected drive) can never be analysed either (T51).
    expect(row({ failed: 2, missing: 3 })).toEqual({ kind: "unreachable", analysed: 5, needed: 7 });
  });

  it.each([
    ["tracks are still due", { failed: 4 }],
    ["tracks wait on a drive that is away", { failed: 4, away: 1 }],
    ["a drive is away even with every counted track done", { away: 1 }],
    ["missing tracks do not cover the ones still due", { failed: 2, missing: 2 }],
    ["missing files sit beside a drive that is away", { failed: 2, missing: 3, away: 1 }],
    ["a track is being analysed", { running: true }],
    ["a scan may be adding tracks", { paused_reason: "scan" }],
    ["nothing is counted yet", { analysed: 0, failed: 0, total: 0, paused_reason: "unavailable" }],
  ] as const)("keeps counting while %s", (_, patch) => {
    expect(row(patch)).toEqual({ kind: "analysing", analysed: 5, needed: 7 });
  });

  it("keeps counting until the sound read catches up with a status that reached the number", () => {
    expect(row({ analysed: 7, failed: 3 }, 6)).toEqual({ kind: "analysing", analysed: 6, needed: 7 });
  });

  it("says nothing once enough is analysed and there is still no mix, before the read, or while the setting is unknown", () => {
    for (const on of [true, false]) {
      for (const analysed of [7, 8]) expect(soundMixState(sound({ analysed }), on, status())).toBeNull();
    }
    expect(soundMixState(null, true, null)).toBeNull();
    expect(soundMixState(sound(), null, null)).toBeNull();
  });
});
