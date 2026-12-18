/// Hover marquee for clipped single-line text (the player bar's title, artist
/// and "From …" lines, the detail pages' titles). Only while the pointer rests
/// on the host (AR-2: nothing idles), never under reduced motion. At rest each
/// line keeps its ellipsis; on hover a line that overflows keeps it through a
/// short first pause, then slides to its end, holds, slides back, holds, and repeats;
/// on leave it eases home. A line that overflows also carries its full text as
/// a tooltip, so it can be read whole without waiting (or without motion).

/// Travel speed, slow enough to read along.
export const MARQUEE_SPEED_PX_S = 30;
/// Longest single pass: a very long line travels faster rather than longer.
export const MARQUEE_MAX_TRAVEL_MS = 5000;
/// Pause at each end of a pass.
export const MARQUEE_HOLD_MS = 1200;
/// Pause before the first pass: short, so hovering reads as a response.
export const MARQUEE_START_MS = 500;
/// Lines that overflow by less than this keep their ellipsis.
const MIN_OVERFLOW_PX = 3;

/// One loop, after the first hold: travel out, hold at the end, travel back,
/// hold at the start. Offsets are where those phases end.
export function marqueeTiming(overflowPx: number) {
  const travel = Math.min((overflowPx / MARQUEE_SPEED_PX_S) * 1000, MARQUEE_MAX_TRAVEL_MS);
  const duration = 2 * (MARQUEE_HOLD_MS + travel);
  return {
    duration,
    offsets: [travel / duration, (travel + MARQUEE_HOLD_MS) / duration, (2 * travel + MARQUEE_HOLD_MS) / duration] as const,
  };
}

/// The line's text as one tooltip line.
function fullText(text: HTMLElement) {
  return (text.textContent ?? "").replace(/\s+/g, " ").trim();
}

/// Svelte action on the hover host. Lines are its `[data-marquee]`
/// descendants (the clipping box: overflow hidden, nowrap, ellipsis) whose
/// first element child is the text that moves.
export function marquee(host: HTMLElement) {
  const reduce = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
  let pending: ReturnType<typeof setTimeout> | undefined;

  function lines() {
    return [...host.querySelectorAll<HTMLElement>("[data-marquee]")]
      .map((box) => ({ box, text: box.firstElementChild as HTMLElement | null }))
      .filter((line): line is { box: HTMLElement; text: HTMLElement } => line.text !== null);
  }

  function reset(box: HTMLElement, text: HTMLElement) {
    box.style.textOverflow = "";
    text.style.display = "";
  }

  /// The tooltip is ours only where we set it: a line's own title is left be.
  function setTooltip(box: HTMLElement, full: string | null) {
    if (full) {
      if (box.hasAttribute("title") && !("marqueeTitle" in box.dataset)) return;
      box.title = full;
      box.dataset.marqueeTitle = "";
    } else if ("marqueeTitle" in box.dataset) {
      box.removeAttribute("title");
      delete box.dataset.marqueeTitle;
    }
  }

  function slide(box: HTMLElement, text: HTMLElement, overflow: number) {
    // Transforms need a box: the text is inline (so the ellipsis works) at
    // rest and through the first hold, and an inline-block, unclipped by the
    // ellipsis, once it moves.
    box.style.textOverflow = "clip";
    text.style.display = "inline-block";
    const { duration, offsets } = marqueeTiming(overflow);
    const end = `translateX(${-overflow}px)`;
    text.animate(
      [
        { transform: "translateX(0)", offset: 0, easing: "ease-in-out" },
        { transform: end, offset: offsets[0] },
        { transform: end, offset: offsets[1], easing: "ease-in-out" },
        { transform: "translateX(0)", offset: offsets[2] },
        { transform: "translateX(0)", offset: 1 },
      ],
      { duration, iterations: Infinity },
    );
  }

  function start() {
    clearTimeout(pending);
    const moving: { box: HTMLElement; text: HTMLElement; overflow: number }[] = [];
    for (const { box, text } of lines()) {
      if (typeof text.getAnimations === "function") for (const running of text.getAnimations()) running.cancel();
      reset(box, text);
      const overflow = box.scrollWidth - box.clientWidth;
      const clipped = overflow >= MIN_OVERFLOW_PX;
      setTooltip(box, clipped ? fullText(text) : null);
      if (clipped && typeof text.animate === "function") moving.push({ box, text, overflow });
    }
    if (moving.length === 0 || reduce()) return;
    pending = setTimeout(() => {
      pending = undefined;
      for (const { box, text, overflow } of moving) slide(box, text, overflow);
    }, MARQUEE_START_MS);
  }

  function stop() {
    clearTimeout(pending);
    pending = undefined;
    for (const { box, text } of lines()) {
      if (typeof text.animate !== "function") continue;
      const running = text.getAnimations();
      if (running.length === 0) continue;
      const from = getComputedStyle(text).transform;
      for (const animation of running) animation.cancel();
      const home = text.animate([{ transform: from === "none" ? "translateX(0)" : from }, { transform: "translateX(0)" }], {
        duration: 350,
        easing: "ease-out",
      });
      home.onfinish = () => reset(box, text);
    }
  }

  host.addEventListener("pointerenter", start);
  host.addEventListener("pointerleave", stop);
  return {
    destroy() {
      clearTimeout(pending);
      host.removeEventListener("pointerenter", start);
      host.removeEventListener("pointerleave", stop);
    },
  };
}
