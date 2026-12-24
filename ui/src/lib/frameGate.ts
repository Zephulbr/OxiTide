// WebKitGTK (Linux) presents every page frame through the app's GTK main
// thread. One small spinning now-playing mark held ~55% of a core at 60 fps
// and ~25% at 30 (`plans/notes/2026-10-28-linux-home-lag.md`), so the loops
// that run for as long as playback does draw at 30 fps there, and near 60 on a
// monitor of 100 Hz and more, where 30 fps shows beside a page that draws every
// refresh (`plans/notes/2026-12-24-linux-frame-pacing.md`).

/// 4 ms of slack: WebKit rounds rAF times to whole ms, so two 60 Hz frames
/// can measure 32 ms, and a tighter step waited for a third (~21 fps).
const LINUX_STEP_MS = 1000 / 30 - 4;
/// Between whole numbers of frames at the usual rates, so every gap is as long as
/// the last: 60 fps at 120 and 240 Hz, 55 at 165, 48 at 144.
const LINUX_FAST_STEP_MS = 14.5;

/// Frames closer together than this come from a monitor of 100 Hz or more.
const FAST_FRAME_MS = 10.5;
/// How many frames in a row settle the monitor's kind. Leaving the fast one takes
/// longer, so a few late frames do not change the loops' pace.
const FAST_AFTER = 8;
const SLOW_AFTER = 60;

/// The first-frame script (index.html) marks WebKitGTK on the root.
export const linux =
  typeof document !== "undefined" && document.documentElement.dataset.platform === "linux";

/// Whether this platform gates its loops (Linux). A turn that a compositor
/// animation draws elsewhere goes through a `frameDue` loop here instead, since
/// WebKitGTK presents every frame of a CSS or Web Animation, `steps()` too.
export const framesGated = linux;

let gateAt = -Infinity;
let seenAt = NaN;
let open = false;
let fast = false;
/// Frames in a row that speak against `fast`.
let against = 0;

/// Learns the monitor's kind from the time between two frames; the window can
/// move to another monitor, so it never stops looking. A gap in the frames (no
/// loop ran) says nothing.
function learnRate(gap: number) {
  if (!(gap > 0 && gap < 100)) return;
  if (gap < FAST_FRAME_MS === fast) {
    against = 0;
  } else if (++against >= (fast ? SLOW_AFTER : FAST_AFTER)) {
    fast = !fast;
    against = 0;
  }
}

/// Whether an always-running rAF loop draws in the frame at `t` (its rAF
/// time), given when it last drew and its own shortest step `ms`. A loop
/// skips the frames this refuses; a skipped frame writes nothing, so it costs
/// nothing to present.
///
/// On Linux one shared gate opens for every loop at once, every ~33 ms (every
/// ~17 on a fast monitor): rAF
/// callbacks of one frame share `t`, so the first to ask decides for all.
/// Loops gated on their own clocks drifted onto alternate frames and
/// presented 60 fps between them.
export function frameDue(t: number, last: number | null = null, ms = 0): boolean {
  if (!linux) return last === null || t - last >= ms;
  if (t !== seenAt) {
    learnRate(t - seenAt);
    seenAt = t;
    open = t - gateAt >= (fast ? LINUX_FAST_STEP_MS : LINUX_STEP_MS);
    if (open) gateAt = t;
  }
  return open;
}

/// Linux stand-in for a CSS `rotate` loop of one turn per `turnMs`: WebKitGTK
/// presents every frame of a CSS animation (a `steps()` timing too), so the
/// turn is drawn on `frameDue`'s frames instead. Off Linux it does nothing and
/// the CSS animation runs; the host's CSS drops that animation under
/// `:root[data-platform="linux"]`. Stopping returns to 0°, as removing the
/// animation does.
export function gatedSpin(node: HTMLElement, options: { spinning: boolean; turnMs: number }) {
  if (!linux) return {};
  let opts = options;
  let raf = 0;
  let angle = 0;
  let last: number | null = null;
  const tick = (t: number) => {
    raf = requestAnimationFrame(tick);
    if (!frameDue(t)) return;
    if (last !== null) angle = (angle + ((t - last) / opts.turnMs) * 360) % 360;
    last = t;
    node.style.transform = `rotate(${angle}deg)`;
  };
  const apply = () => {
    cancelAnimationFrame(raf);
    raf = 0;
    last = null;
    if (opts.spinning) {
      raf = requestAnimationFrame(tick);
    } else {
      angle = 0;
      node.style.transform = "";
    }
  };
  apply();
  return {
    update(next: { spinning: boolean; turnMs: number }) {
      if (next.spinning === opts.spinning && next.turnMs === opts.turnMs) return;
      opts = next;
      apply();
    },
    destroy() {
      cancelAnimationFrame(raf);
    },
  };
}
