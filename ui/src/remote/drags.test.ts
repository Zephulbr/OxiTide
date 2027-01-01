// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { drags, type Drags } from "./drags";
import { HOLD_MS } from "./gestures";

let node: HTMLElement;
let button: HTMLButtonElement;
let tapped: ReturnType<typeof vi.fn>;
let stop: (() => void) | undefined;

function handlers(patch: Partial<Drags> = {}) {
  return { claim: vi.fn(() => true), drag: vi.fn(), end: vi.fn(), ...patch } satisfies Drags;
}

function use(h: Drags) {
  const action = drags(node, h);
  stop = () => action?.destroy?.();
  return action;
}

function send(type: string, x: number, y: number, t: number, init: PointerEventInit = {}) {
  const event = new PointerEvent(type, {
    bubbles: true,
    cancelable: true,
    pointerId: 1,
    isPrimary: true,
    clientX: x,
    clientY: y,
    ...init,
  });
  Object.defineProperty(event, "timeStamp", { value: t });
  button.dispatchEvent(event);
}

beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = "<div><button>Song</button></div>";
  node = document.querySelector("div")!;
  button = document.querySelector("button")!;
  tapped = vi.fn();
  button.addEventListener("click", tapped);
});

afterEach(() => {
  stop?.();
  stop = undefined;
  vi.useRealTimers();
});

describe("drags", () => {
  it("takes the finger once it decides, and swallows the tap that ends it", () => {
    const h = handlers();
    use(h);
    send("pointerdown", 100, 100, 0);
    send("pointermove", 104, 100, 16);
    expect(h.claim).not.toHaveBeenCalled();
    send("pointermove", 120, 100, 32);
    send("pointermove", 150, 100, 48);
    expect(h.claim).toHaveBeenCalledOnce();
    expect(h.claim).toHaveBeenCalledWith(expect.objectContaining({ axis: "x", sign: 1 }), button);
    expect(h.drag).toHaveBeenCalledTimes(2);
    send("pointerup", 150, 100, 50);
    button.click();
    expect(h.end).toHaveBeenCalledWith(expect.objectContaining({ dx: 30 }), 50, true);
    expect(tapped).not.toHaveBeenCalled();
    button.click();
    expect(tapped).toHaveBeenCalledOnce();
  });

  it("leaves a tap alone", () => {
    const h = handlers();
    use(h);
    send("pointerdown", 100, 100, 0);
    send("pointerup", 102, 100, 60);
    button.click();
    expect(tapped).toHaveBeenCalledOnce();
    expect(h.end).not.toHaveBeenCalled();
  });

  it("lets go of a finger nobody claims", () => {
    const h = handlers({ claim: vi.fn(() => false) });
    use(h);
    send("pointerdown", 100, 100, 0);
    send("pointermove", 100, 130, 16);
    send("pointermove", 140, 130, 32);
    send("pointerup", 140, 130, 48);
    expect(h.claim).toHaveBeenCalledOnce();
    expect(h.drag).not.toHaveBeenCalled();
    expect(h.end).not.toHaveBeenCalled();
  });

  it("says when the system took the finger", () => {
    const h = handlers();
    use(h);
    send("pointerdown", 100, 100, 0);
    send("pointermove", 60, 100, 16);
    send("pointercancel", 0, 0, 32);
    expect(h.end).toHaveBeenCalledWith(expect.anything(), 32, false);
  });

  it("ignores a second finger and a right click", () => {
    const h = handlers();
    use(h);
    send("pointerdown", 100, 100, 0, { button: 2 });
    send("pointermove", 160, 100, 16);
    send("pointerdown", 100, 100, 20);
    send("pointerdown", 300, 100, 24, { pointerId: 2, isPrimary: false });
    send("pointermove", 200, 100, 32, { pointerId: 2, isPrimary: false });
    expect(h.claim).not.toHaveBeenCalled();
    send("pointermove", 130, 100, 48);
    send("pointerup", 200, 100, 50, { pointerId: 2, isPrimary: false });
    expect(h.end).not.toHaveBeenCalled();
    send("pointerup", 130, 100, 60);
    expect(h.end).toHaveBeenCalledOnce();
  });

  it("opens the menu of a held song, once, and swallows the tap", () => {
    const hold = vi.fn(() => true);
    const h = handlers({ hold });
    use(h);
    send("pointerdown", 100, 100, 0);
    vi.advanceTimersByTime(HOLD_MS - 1);
    expect(hold).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(hold).toHaveBeenCalledWith(button);
    send("pointermove", 160, 100, 600);
    send("pointerup", 160, 100, 620);
    button.click();
    expect(tapped).not.toHaveBeenCalled();
    expect(h.claim).not.toHaveBeenCalled();
  });

  it("swallows that tap on what has opened under the finger too, and only that one", () => {
    use(handlers({ hold: () => true }));
    const scrim = document.body.appendChild(document.createElement("i"));
    const shut = vi.fn();
    scrim.addEventListener("click", shut);
    send("pointerdown", 100, 100, 0);
    vi.advanceTimersByTime(HOLD_MS);
    // A second finger is nobody's.
    scrim.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerId: 2, isPrimary: false }));
    scrim.click();
    expect(shut).not.toHaveBeenCalled();
    scrim.click();
    expect(shut).toHaveBeenCalledOnce();
    // No tap came at the end of this one, so the next is meant.
    send("pointerdown", 100, 100, 1000);
    vi.advanceTimersByTime(HOLD_MS);
    scrim.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, isPrimary: true }));
    scrim.click();
    expect(shut).toHaveBeenCalledTimes(2);
  });

  it("does not hold a finger that moved or lifted", () => {
    const hold = vi.fn(() => true);
    use(handlers({ hold, claim: () => false }));
    send("pointerdown", 100, 100, 0);
    send("pointermove", 100, 120, 100);
    vi.advanceTimersByTime(HOLD_MS);
    send("pointerdown", 100, 100, 1000);
    send("pointerup", 100, 100, 1100);
    vi.advanceTimersByTime(HOLD_MS);
    expect(hold).not.toHaveBeenCalled();
  });

  it("keeps Chromium, and only that, from scrolling with a finger it took", () => {
    const agent = vi.spyOn(navigator, "userAgent", "get");
    agent.mockReturnValue("Mozilla/5.0 (Linux; Android 16) AppleWebKit/537.36 Chrome/148.0.0.0 Mobile Safari/537.36");
    const touch = () => {
      const event = new Event("touchmove", { bubbles: true, cancelable: true });
      button.dispatchEvent(event);
      return event.defaultPrevented;
    };
    use(handlers());
    send("pointerdown", 100, 100, 0);
    expect(touch()).toBe(false);
    send("pointermove", 130, 100, 16);
    expect(touch()).toBe(true);
    send("pointerup", 130, 100, 32);
    expect(touch()).toBe(false);
    stop?.();
    agent.mockReturnValue("Mozilla/5.0 (Android 17; Mobile; rv:162.0) Gecko/162.0 Firefox/162.0");
    use(handlers());
    send("pointerdown", 100, 100, 100);
    send("pointermove", 130, 100, 116);
    expect(touch()).toBe(false);
    agent.mockRestore();
  });

  it("decides with the first move another browser asks about, and only while it has to ask", () => {
    const agent = vi.spyOn(navigator, "userAgent", "get");
    agent.mockReturnValue("Mozilla/5.0 (Android 17; Mobile; rv:162.0) Gecko/162.0 Firefox/162.0");
    /// Whether the browser may scroll with a finger that is `dy` along.
    const scrolls = (dy: number) => {
      send("pointerdown", 100, 100, 0);
      send("pointermove", 100, 100 + dy, 16);
      const event = new Event("touchmove", { bubbles: true, cancelable: true });
      button.dispatchEvent(event);
      send("pointerup", 100, 100 + dy, 32);
      return !event.defaultPrevented;
    };
    const claim = vi.fn((finger: { sign: number }) => finger.sign > 0);
    const h = handlers({ claim, asks: true });
    const action = use(h);
    expect(scrolls(5)).toBe(false);
    expect(h.end).toHaveBeenCalledOnce();
    expect(scrolls(-5)).toBe(true);
    expect(claim).toHaveBeenCalledTimes(2);
    expect(scrolls(2)).toBe(true);
    expect(claim).toHaveBeenCalledTimes(2);
    action?.update?.({ ...h, asks: false });
    expect(scrolls(30)).toBe(true);
    action?.update?.(h);
    expect(scrolls(30)).toBe(false);
    agent.mockRestore();
  });

  it("uses its newest handlers and stops when it is gone", () => {
    const before = handlers();
    const after = handlers();
    const action = use(before);
    action?.update?.(after);
    send("pointerdown", 100, 100, 0);
    send("pointermove", 130, 100, 16);
    expect(before.claim).not.toHaveBeenCalled();
    expect(after.drag).toHaveBeenCalledOnce();
    stop?.();
    send("pointermove", 160, 100, 32);
    send("pointerup", 160, 100, 48);
    expect(after.end).not.toHaveBeenCalled();
  });
});
