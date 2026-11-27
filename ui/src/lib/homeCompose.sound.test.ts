import { describe, expect, it } from "vitest";
import type { AnalysisStatus, LocalMixShelf, LocalSoundMixes } from "./api";
import { composeHome, type HomeInput } from "./homeCompose";

function shelf(kind: LocalMixShelf["kind"], id: string): LocalMixShelf {
  return { id, kind, parts: {}, track_count: 30, covers: [] };
}

const SHELVES = [shelf("recent", "recent"), shelf("rediscover", "rediscover")];
const SOUND = [shelf("similar", "similar:t9"), shelf("flow", "flow:calm"), shelf("flow", "flow:lively")];

const sound = (patch: Partial<LocalSoundMixes> = {}): LocalSoundMixes => ({
  shelves: [],
  analysed: 3,
  needed: 7,
  ...patch,
});

function input(patch: Partial<HomeInput> = {}): HomeInput {
  return {
    local: "on",
    tidal: "live",
    shelves: SHELVES,
    shelvesLoaded: true,
    sound: sound({ shelves: SOUND, analysed: 7 }),
    analysisOn: true,
    analysis: null,
    ...patch,
  };
}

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

const kinds = (patch: Partial<HomeInput> = {}) => composeHome(input(patch)).map((block) => block.kind);

describe("the sound mixes on Home", () => {
  it("come after Local's other shelves and before TIDAL's editorial rows, in the order sent", () => {
    const blocks = composeHome(input());
    expect(blocks.map((block) => block.kind)).toEqual([
      "local-shelves",
      "tidal-personal",
      "local-shelves",
      "local-sound",
      "tidal-editorial",
    ]);
    const carousel = blocks[3];
    expect(carousel.kind === "local-sound" && carousel.shelves.map((s) => s.id)).toEqual([
      "similar:t9",
      "flow:calm",
      "flow:lively",
    ]);
  });

  it("sit before the sign-in invitation, and need no TIDAL", () => {
    expect(kinds({ tidal: "signed_out" })).toEqual(["local-shelves", "local-shelves", "local-sound", "tidal-invite"]);
    expect(kinds({ tidal: "off" })).toEqual(["local-shelves", "local-shelves", "local-sound"]);
  });

  it("keep the empty-library line away when they are all there is", () => {
    expect(kinds({ tidal: "off", shelves: [] })).toEqual(["local-sound"]);
  });

  it("explain themselves while the library is analysed, with the backend's numbers", () => {
    const blocks = composeHome(input({ tidal: "off", sound: sound() }));
    expect(blocks[blocks.length - 1]).toEqual({ kind: "local-analysing", analysed: 3, needed: 7 });
  });

  it("offer the setting when Analyse library is off", () => {
    expect(kinds({ tidal: "off", sound: sound(), analysisOn: false })).toEqual([
      "local-shelves",
      "local-shelves",
      "local-analysis-off",
    ]);
    // Whatever the progress says: turning it on is what is missing.
    expect(kinds({ tidal: "off", sound: sound(), analysisOn: false, analysis: status() })).toEqual([
      "local-shelves",
      "local-shelves",
      "local-analysis-off",
    ]);
  });

  const row = (patch: Partial<AnalysisStatus>, analysed = 5) => {
    const blocks = composeHome(input({ tidal: "off", sound: sound({ analysed }), analysis: status(patch) }));
    return blocks[blocks.length - 1];
  };

  it("say what they need once nothing is left to analyse and the library is under it", () => {
    expect(row({})).toEqual({ kind: "local-sound-unreachable", analysed: 5, needed: 7 });
    // The status is the newer read: a cached sound answer may still count fewer.
    expect(row({}, 2)).toEqual({ kind: "local-sound-unreachable", analysed: 5, needed: 7 });
    // Every try failed.
    expect(row({ analysed: 0, failed: 10 }, 0)).toEqual({
      kind: "local-sound-unreachable",
      analysed: 0,
      needed: 7,
    });
    // A finished library says so whatever else holds the job back.
    expect(row({ paused_reason: "battery" }).kind).toBe("local-sound-unreachable");
    // Deleted files (gone from a connected drive) can never be analysed either (T51).
    expect(row({ failed: 2, missing: 3 })).toEqual({ kind: "local-sound-unreachable", analysed: 5, needed: 7 });
    expect(row({ analysed: 0, failed: 0, missing: 10 }, 0)).toEqual({
      kind: "local-sound-unreachable",
      analysed: 0,
      needed: 7,
    });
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
  ] as const)("keep counting while %s", (_, patch) => {
    expect(row(patch)).toEqual({ kind: "local-analysing", analysed: 5, needed: 7 });
  });

  it("keep counting until the sound read catches up with a status that reached the number", () => {
    expect(row({ analysed: 7, failed: 3 }, 6)).toEqual({ kind: "local-analysing", analysed: 6, needed: 7 });
  });

  it("say nothing once enough is analysed and there is still no sound mix, whatever the setting", () => {
    for (const analysisOn of [true, false]) {
      for (const analysed of [7, 8]) {
        expect(kinds({ tidal: "off", sound: sound({ analysed }), analysisOn, analysis: status() })).toEqual([
          "local-shelves",
          "local-shelves",
        ]);
      }
    }
  });

  it("show nothing before they are read, while the setting is unknown, or with Local off", () => {
    expect(kinds({ tidal: "off", sound: null })).toEqual(["local-shelves", "local-shelves"]);
    expect(kinds({ tidal: "off", sound: sound(), analysisOn: null })).toEqual(["local-shelves", "local-shelves"]);
    expect(kinds({ local: "off" })).toEqual(["tidal-personal", "tidal-editorial"]);
    expect(kinds({ local: "off", sound: sound() })).toEqual(["tidal-personal", "tidal-editorial"]);
  });

  it("stand beside the empty-library line while neither has anything yet", () => {
    expect(kinds({ tidal: "off", shelves: [], sound: sound() })).toEqual(["local-empty", "local-analysing"]);
  });
});
