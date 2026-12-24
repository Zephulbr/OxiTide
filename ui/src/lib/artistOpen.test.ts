// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { appearance } from "./appearance.svelte";
import { beginArtistOpen, cancelArtistOpen, playArtistOpen, takeArtistOpen } from "./artistOpen";

const animated: { node: Element; frames: Keyframe[] }[] = [];

function boxed(node: HTMLElement, left: number, top: number, width: number, height: number) {
  node.getBoundingClientRect = () => ({ left, top, width, height }) as DOMRect;
  return node;
}

function part(name: string) {
  const node = document.createElement("span");
  node.dataset.openPart = name;
  return node;
}

function panel() {
  const node = boxed(document.createElement("section"), 340, 170, 1200, 300);
  node.className = "spot";
  node.append(boxed(part("face"), 364, 194, 140, 140));
  document.body.append(node);
  return node;
}

const ghosts = () => document.querySelectorAll('[aria-hidden="true"].spot');

beforeEach(() => {
  vi.useFakeTimers();
  animated.length = 0;
  Element.prototype.animate = function (this: Element, frames: Keyframe[]) {
    animated.push({ node: this, frames });
    return { finished: Promise.resolve() } as unknown as Animation;
  } as unknown as typeof Element.prototype.animate;
});
afterEach(() => {
  cancelArtistOpen();
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.body.replaceChildren();
});

describe("opening an artist from the panel", () => {
  it("holds a copy of the panel, which only the opened artist's header takes, once", () => {
    beginArtistOpen("local:a1", panel(), null);
    expect(ghosts()).toHaveLength(1);
    expect(takeArtistOpen("local:a2")).toBeNull();
    expect(takeArtistOpen(undefined)).toBeNull();
    expect(takeArtistOpen("local:a1")).not.toBeNull();
    expect(takeArtistOpen("local:a1")).toBeNull();
  });

  it("drops the copy when no header takes it in time", async () => {
    beginArtistOpen("local:a1", panel(), null);
    await vi.advanceTimersByTimeAsync(700);
    expect(ghosts()).toHaveLength(0);
    expect(takeArtistOpen("local:a1")).toBeNull();
  });

  it("does nothing with reduced motion, or for a panel that is not shown", () => {
    beginArtistOpen("local:a1", boxed(document.createElement("section"), 0, 0, 0, 0), null);
    expect(takeArtistOpen("local:a1")).toBeNull();
    vi.spyOn(appearance, "reducedMotion", "get").mockReturnValue(true);
    beginArtistOpen("local:a1", panel(), null);
    expect(ghosts()).toHaveLength(0);
    expect(takeArtistOpen("local:a1")).toBeNull();
  });

  it("starts the header at the panel's box and each part at its place in the panel", async () => {
    beginArtistOpen("local:a1", panel(), null);
    const hero = boxed(document.createElement("header"), 28, 90, 1512, 332);
    const face = boxed(part("face"), 60, 126, 280, 280);
    // A part moves with the header once that moves: its place at rest is read before.
    const moving = () => animated.some((entry) => entry.node === hero);
    face.getBoundingClientRect = () => ({ left: 60, top: moving() ? 206 : 126, width: 280, height: 280 }) as DOMRect;
    hero.append(face);
    document.body.append(hero);
    playArtistOpen(takeArtistOpen("local:a1")!, hero);

    const grow = animated.find((entry) => entry.node === hero)!.frames[0];
    expect(grow.transform).toBe("translateY(80px)");
    // Panel and header end at the same right edge; 312px of the header lie left of the panel.
    expect(grow.clipPath).toContain("inset(0 0px 32px 312px");
    // 194 - 126 is 68 down; the header itself starts 80 down, so the face starts 12 up.
    expect(animated.find((entry) => entry.node === face)!.frames[0].transform).toBe(
      "translate(304px, -12px) scale(0.5)",
    );
    await vi.runAllTimersAsync();
    expect(ghosts()).toHaveLength(0);
    expect(hero.style.zIndex).toBe("");
  });
});
