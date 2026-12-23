import type { TransitionConfig } from "svelte/transition";

/// How long a settings row takes to open or close, in ms.
export const EXPAND_MS = 280;
/// A mode change restyles the whole page in one long frame; the rows start after it.
const START_MS = 50;

/// `--ease-in-out` is close to this; a transition needs it as a function.
const ease = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2);

let settled: ReturnType<typeof setTimeout> | undefined;
/// Marks a mode change on <html> while rows open and close (`data-switching`, app.css).
/// The cover colours' slow fade restyles the whole page at every step, so it waits until then.
export function switching() {
  const root = document.documentElement;
  root.dataset.switching = "";
  clearTimeout(settled);
  settled = setTimeout(() => {
    settled = undefined;
    delete root.dataset.switching;
    const run = waiting;
    waiting = undefined;
    run?.();
  }, START_MS + EXPAND_MS + 20);
}

let waiting: (() => void) | undefined;
/// Runs `work` now, or once a mode change's rows have settled. Only the newest call is kept, so a
/// later one always wins.
export function whenSettled(work: () => void) {
  if (settled === undefined) {
    waiting = undefined;
    work();
  } else {
    waiting = work;
  }
}

/// Opens a row in place: its height grows from nothing, so everything below glides along, and
/// what is in it fades in once there is room for it. Closing runs the same way back. Rows that
/// share a card's spare height (`flex-grow`) take and give their share gradually, so nothing jumps
/// at either end. `gap` is the space the container puts between its rows. Off, or with reduced
/// motion, the change is immediate.
export function expand(node: HTMLElement, { on = true, gap = 0 }: { on?: boolean; gap?: number } = {}): TransitionConfig {
  if (!on || typeof node.animate !== "function" || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    return { duration: 0 };
  }
  const style = getComputedStyle(node);
  const grow = parseFloat(style.flexGrow) || 0;
  const [top, bottom, border] = [style.paddingTop, style.paddingBottom, style.borderTopWidth].map(parseFloat);
  const inline = node.style.flexGrow;
  node.style.flexGrow = "0";
  const height = node.getBoundingClientRect().height;
  node.style.flexGrow = inline;
  return {
    delay: START_MS,
    duration: EXPAND_MS,
    easing: ease,
    css: (t) =>
      `box-sizing: border-box; overflow: hidden; min-height: 0; flex-grow: ${grow * t}; height: ${height * t}px;` +
      `padding-top: ${top * t}px; padding-bottom: ${bottom * t}px; border-top-width: ${border * t}px;` +
      `margin-top: ${-gap * (1 - t)}px; opacity: ${Math.max(0, (t - 0.35) / 0.65)};`,
  };
}
