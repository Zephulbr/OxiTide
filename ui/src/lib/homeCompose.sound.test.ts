import { describe, expect, it } from "vitest";
import type { LocalMixShelf, LocalSoundMixes } from "./api";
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
    ...patch,
  };
}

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
  });

  it("say nothing once enough is analysed and there is still no sound mix, whatever the setting", () => {
    for (const analysisOn of [true, false]) {
      for (const analysed of [7, 8]) {
        expect(kinds({ tidal: "off", sound: sound({ analysed }), analysisOn })).toEqual([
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
