import type { ActionReturn } from "svelte/action";
import { Finger, HOLD_MS } from "./gestures";

export interface Drags {
  /// The finger has decided (`finger.axis`, `finger.sign`). True takes it; false leaves it to the browser and to
  /// whatever else listens. `start` is what it went down on.
  claim(finger: Finger, start: Element): boolean;
  drag(finger: Finger): void;
  /// `lifted` is false when the browser or the system took the finger away: then nothing went through.
  end(finger: Finger, t: number, lifted: boolean): void;
  /// The finger rested without moving. True takes it: the tap that follows is swallowed.
  hold?(start: Element): boolean;
  /// A finger may be taken where the browser would scroll with it. It has to ask first then, which every scroll there
  /// waits for, so only while it may be so.
  asks?: boolean;
}

/// Chromium makes a scroll of its own of a quick swipe even where `touch-action` forbids it, and drops every tap
/// until that has run out, for up to a second and more. Refusing its touch events is the only way to keep it from
/// that. Then it has to ask the page before each scroll starts, so the others are spared it, but for `Drags.asks`.
/// (No word boundary before the name: without a window it calls itself HeadlessChrome.)
const flings = () => /Chrome\//.test(navigator.userAgent);

/// What begins something new, so that a click after it is meant.
const FRESH = ["pointerdown", "keydown"] as const;

/// Feeds one finger at a time to `handlers` (`use:drags={…}`). A second finger is ignored. The tap that ends a
/// drag never reaches what is under it. What the browser may still do by itself is the element's `touch-action`.
export function drags(node: HTMLElement, handlers: Drags): ActionReturn<Drags> {
  let now = handlers;
  let finger: Finger | null = null;
  let start: Element | null = null;
  let taken = false;
  let swallow = false;
  let resting: ReturnType<typeof setTimeout> | null = null;

  const stopResting = () => {
    if (resting) clearTimeout(resting);
    resting = null;
  };
  const forget = () => {
    stopResting();
    finger = null;
    start = null;
    taken = false;
  };
  /// The click that may come when the finger lifts is not for anybody: not for what it lay on, nor for what has
  /// opened under it meanwhile (a song's menu). The next finger or key counts again.
  const swallowClick = () => {
    if (swallow) return;
    swallow = true;
    window.addEventListener("click", click, true);
    for (const type of FRESH) window.addEventListener(type, fresh, true);
  };
  const spareClick = () => {
    swallow = false;
    window.removeEventListener("click", click, true);
    for (const type of FRESH) window.removeEventListener(type, fresh, true);
  };
  const fresh = (event: Event) => {
    if (!(event instanceof PointerEvent) || event.isPrimary) spareClick();
  };
  const click = (event: MouseEvent) => {
    spareClick();
    event.preventDefault();
    event.stopPropagation();
  };
  const take = (id: number) => {
    taken = true;
    swallowClick();
    try {
      node.setPointerCapture?.(id);
    } catch {
      // The finger is already gone; its end still arrives.
    }
  };

  const down = (event: PointerEvent) => {
    if (finger || !event.isPrimary || event.button !== 0 || !(event.target instanceof Element)) return;
    finger = new Finger(event.pointerId, event.clientX, event.clientY, event.timeStamp);
    start = event.target;
    if (now.hold) {
      resting = setTimeout(() => {
        resting = null;
        if (!finger || !start || !now.hold?.(start)) return;
        swallowClick();
        finger = null;
      }, HOLD_MS);
    }
  };
  const decided = () => {
    if (!finger || !start) return;
    stopResting();
    if (now.claim(finger, start)) take(finger.id);
    else forget();
  };
  const move = (event: PointerEvent) => {
    if (!finger || event.pointerId !== finger.id) return;
    if (finger.move(event.clientX, event.clientY, event.timeStamp)) decided();
    if (finger && taken) now.drag(finger);
  };
  const up = (event: PointerEvent) => {
    if (!finger || event.pointerId !== finger.id) return;
    const ended = finger;
    const was = taken;
    forget();
    if (was) now.end(ended, event.timeStamp, event.type === "pointerup");
  };
  // A long press on a cover or a link opens the browser's own menu, and a mouse drags the picture away.
  const menu = (event: Event) => {
    if (now.hold && (resting || swallow)) event.preventDefault();
  };
  const native = (event: Event) => event.preventDefault();
  const own = (event: Event) => {
    // Firefox goes by the answer to the first move it tells of, which can come before the finger has decided.
    if (now.asks && finger?.settle()) decided();
    if (taken && event.cancelable) event.preventDefault();
  };
  let owns = false;
  const listen = () => {
    const wanted = flings() || !!now.asks;
    if (wanted === owns) return;
    owns = wanted;
    if (owns) node.addEventListener("touchmove", own, { passive: false });
    else node.removeEventListener("touchmove", own);
  };
  listen();

  node.addEventListener("pointerdown", down);
  node.addEventListener("pointermove", move);
  node.addEventListener("pointerup", up);
  node.addEventListener("pointercancel", up);
  node.addEventListener("contextmenu", menu);
  node.addEventListener("dragstart", native);

  return {
    update(next) {
      now = next;
      listen();
    },
    destroy() {
      forget();
      spareClick();
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("pointermove", move);
      node.removeEventListener("pointerup", up);
      node.removeEventListener("pointercancel", up);
      node.removeEventListener("contextmenu", menu);
      node.removeEventListener("dragstart", native);
      node.removeEventListener("touchmove", own);
    },
  };
}
