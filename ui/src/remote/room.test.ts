// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Backdrop from "./components/Backdrop.svelte";
import { FRAME_KEY } from "./context";
import { soften } from "./room";
import { Shell } from "./shell";

function drawn(width: number, height: number) {
  const pen = { filter: "none", drawImage: vi.fn() };
  const canvas = { width: 0, height: 0, getContext: () => pen } as unknown as HTMLCanvasElement;
  soften(canvas, { naturalWidth: width, naturalHeight: height } as HTMLImageElement, 1.2, 0.5);
  return { pen, canvas, at: pen.drawImage.mock.calls[0]?.slice(1) };
}

describe("the room's picture", () => {
  it("is drawn small, soft, more colourful and as bright as it may be", () => {
    const { pen, canvas, at } = drawn(320, 320);
    expect([canvas.width, canvas.height]).toEqual([96, 96]);
    expect(pen.filter).toBe("blur(6px) saturate(1.2) brightness(0.5)");
    expect(at).toEqual([0, 0, 96, 96]);
  });

  it("fills its square with the middle of a picture that is not square", () => {
    expect(drawn(640, 320).at).toEqual([-48, 0, 192, 96]);
    expect(drawn(320, 640).at).toEqual([0, -48, 96, 192]);
  });

  it("stays empty when the picture did not load", () => {
    const { pen, canvas } = drawn(0, 0);
    expect(pen.drawImage).not.toHaveBeenCalled();
    expect(canvas.width).toBe(96);
  });
});

describe("the room", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  function room() {
    const shell = new Shell();
    const { container } = render(Backdrop, { props: { cover: null }, context: new Map([[FRAME_KEY, { shell }]]) });
    return { shell, still: () => container.querySelector(".backdrop")!.classList.contains("still") };
  }

  it("stands still while the player or the tabs move", () => {
    const { shell, still } = room();
    expect(still()).toBe(false);
    shell.player.set(0.4);
    expect(still()).toBe(true);
    vi.advanceTimersByTime(300);
    expect(still()).toBe(false);
    shell.tab.set(0.5);
    expect(still()).toBe(true);
  });

  it("stands still while anything scrolls, and drifts on after", () => {
    const { still } = room();
    const list = document.body.appendChild(document.createElement("div"));
    expect(still()).toBe(false);
    list.dispatchEvent(new Event("scroll"));
    expect(still()).toBe(true);
    vi.advanceTimersByTime(200);
    list.dispatchEvent(new Event("scroll"));
    vi.advanceTimersByTime(200);
    expect(still()).toBe(true);
    vi.advanceTimersByTime(100);
    expect(still()).toBe(false);
    list.remove();
  });
});
