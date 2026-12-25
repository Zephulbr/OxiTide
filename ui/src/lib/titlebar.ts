/// Custom window chrome (Windows, Linux): the top band of every shell doubles as the title
/// bar. A press there on anything that is not a control drags the window; on Linux the
/// desktop says what a double and a right click do. Rust owns whether the chrome is active
/// (`get_window_chrome`).

import type { WindowChrome } from "./api";

/// Height of the drag band and the caption buttons, in CSS px. Mirrors
/// `--titlebar-h` in app.css.
export const TITLEBAR_HEIGHT = 32;

/// Elements that keep their own pointer behaviour inside the band.
const INTERACTIVE = [
  "button",
  "a[href]",
  "input",
  "select",
  "textarea",
  "label",
  "summary",
  "[contenteditable='']",
  "[contenteditable='true']",
  "[role='button']",
  "[role='slider']",
  "[role='tab']",
  "[role='treeitem']",
  "[role='option']",
  "[role='menuitem']",
  "[role='checkbox']",
  "[role='switch']",
  "[tabindex]:not([tabindex='-1'])",
  "[draggable='true']",
  "[data-no-drag]",
].join(",");

/// Whether a primary press at `clientY` on `target` should move the window.
export function isDragTarget(target: EventTarget | null, clientY: number): boolean {
  if (clientY < 0 || clientY >= TITLEBAR_HEIGHT) return false;
  if (!(target instanceof Element)) return false;
  return target.closest(INTERACTIVE) === null;
}

/// One caption button's width, in CSS px. Mirrors `.cap` in WindowControls.svelte.
export const CAPTION_WIDTH = 46;

/// Tells the stylesheets about the title bar: `data-chrome` gives every shell its band, and
/// the custom properties how much of each top corner the buttons take.
export function applyWindowChrome(root: HTMLElement, chrome: WindowChrome) {
  const custom = chrome.bar === "custom";
  if (custom) root.dataset.chrome = "custom";
  else delete root.dataset.chrome;
  root.dataset.captionLeft = String(custom && chrome.left.length > 0);
  root.style.setProperty("--caption-left", `${custom ? chrome.left.length * CAPTION_WIDTH : 0}px`);
  root.style.setProperty("--caption-right", `${custom ? chrome.right.length * CAPTION_WIDTH : 0}px`);
}
