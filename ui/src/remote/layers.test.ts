// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Layers, type Layer } from "./layers.svelte";

let layers: Layers;
let stop: () => void;

/// jsdom answers `history.go` and Back in a later task, as a browser does.
const settle = () => new Promise((done) => setTimeout(done, 30));
const back = async () => {
  history.back();
  await settle();
};
const stateLayers = () => (history.state as { layers?: string[] } | null)?.layers ?? [];

beforeEach(() => {
  history.pushState(null, "", "#/home");
  layers = new Layers();
  stop = layers.start();
});

afterEach(async () => {
  await settle();
  stop();
});

describe("layers", () => {
  it("closes one at a time with Back, then the page", async () => {
    location.hash = "/album/1";
    await settle();
    layers.show("player");
    layers.show("panel");
    layers.show("sheet");
    expect(layers.open).toEqual(["player", "panel", "sheet"]);
    await back();
    expect(layers.open).toEqual(["player", "panel"]);
    await back();
    expect(layers.open).toEqual(["player"]);
    await back();
    expect(layers.open).toEqual([]);
    expect(location.hash).toBe("#/album/1");
    await back();
    expect(location.hash).toBe("#/home");
  });

  it("closes by hand without leaving a dead step behind", async () => {
    location.hash = "/album/1";
    await settle();
    layers.show("player");
    layers.show("sheet");
    await settle();
    layers.close("sheet");
    layers.close("player");
    expect(layers.open).toEqual([]);
    await settle();
    expect(location.hash).toBe("#/album/1");
    await back();
    expect(location.hash).toBe("#/home");
  });

  it("takes what lies over a layer with it", async () => {
    layers.show("player");
    layers.show("panel");
    layers.show("sheet");
    await settle();
    layers.close("panel");
    expect(layers.open).toEqual(["player"]);
    await settle();
    expect(stateLayers()).toEqual(["player"]);
  });

  it("copes with a change while the last one is on its way", async () => {
    layers.show("player");
    await settle();
    layers.close("player");
    layers.show("player");
    layers.show("sheet");
    layers.close("sheet");
    layers.show("panel");
    expect(layers.open).toEqual(["player", "panel"]);
    await settle();
    expect(layers.open).toEqual(["player", "panel"]);
    expect(stateLayers()).toEqual(["player", "panel"]);
    await back();
    await back();
    expect(layers.open).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it("opens a page from the player, and Back leads to the page before", async () => {
    layers.show("player");
    layers.show("sheet");
    await settle();
    layers.go("#/artist/7");
    expect(layers.open).toEqual([]);
    await settle();
    expect(location.hash).toBe("#/artist/7");
    await back();
    expect(location.hash).toBe("#/home");
    expect(layers.open).toEqual([]);
  });

  it("opens the same layer once", async () => {
    layers.show("player");
    layers.show("player");
    await settle();
    await back();
    expect(layers.open).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it.each<[Layer[], Layer[]]>([
    [["player", "panel"], ["player", "panel"]],
    [["player", "sheet"], ["player"]],
    [["sheet"], []],
    [["panel"], []],
  ])("after a reload over %j, %j is open and Back has no dead step", async (was, now) => {
    stop();
    const over: Layer[] = [];
    for (const layer of was) {
      over.push(layer);
      history.pushState({ layers: [...over] }, "");
    }
    layers = new Layers();
    stop = layers.start();
    expect(layers.open).toEqual(now);
    await settle();
    expect(layers.open).toEqual(now);
    for (let left = now.length; left > 0; left -= 1) {
      expect(layers.open).toHaveLength(left);
      await back();
    }
    expect(layers.open).toEqual([]);
    expect(location.hash).toBe("#/home");
  });

  it("reads nothing into a state it did not write", () => {
    stop();
    for (const state of [null, 3, "player", { layers: "player" }, { layers: [1, "nope"] }]) {
      history.replaceState(state, "");
      layers = new Layers();
      stop = layers.start();
      expect(layers.open).toEqual([]);
      stop();
    }
  });
});
