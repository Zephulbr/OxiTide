/// Hover marquee for clipped single-line text (the player bar's title, artist
/// and "From …" lines, the detail pages' titles). A line that overflows has
/// no ellipsis: its edges fade out where letters are hidden past them (the
/// right edge at rest), as the queue and the Home rows fade, and it carries
/// its full text as a tooltip. While the pointer rests on the host (AR-2:
/// nothing idles; never under reduced motion), after a short pause it slides
/// to its end, holds, slides back, holds, and repeats, each fade following the
/// hidden run on its side; on leave it eases home.

/// Travel speed, slow enough to read along.
export const MARQUEE_SPEED_PX_S = 30;
/// Longest single pass: a very long line travels faster rather than longer.
export const MARQUEE_MAX_TRAVEL_MS = 5000;
/// Pause at each end of a pass.
export const MARQUEE_HOLD_MS = 1200;
/// Pause before the first pass: short, so hovering reads as a response.
export const MARQUEE_START_MS = 500;
/// Fade width when a line sets no `--marquee-fade`.
const DEFAULT_FADE_PX = 20;
/// Lines that overflow by less than this count as fitting.
const MIN_OVERFLOW_PX = 3;

/// One loop, after the first pause: travel out, hold at the end, travel back,
/// hold at the start. Offsets are where those phases end.
export function marqueeTiming(overflowPx: number) {
  const travel = Math.min((overflowPx / MARQUEE_SPEED_PX_S) * 1000, MARQUEE_MAX_TRAVEL_MS);
  const duration = 2 * (MARQUEE_HOLD_MS + travel);
  return {
    duration,
    offsets: [travel / duration, (travel + MARQUEE_HOLD_MS) / duration, (2 * travel + MARQUEE_HOLD_MS) / duration] as const,
  };
}

/// Fade widths for a line moved `shift` px along `overflow` px of hidden
/// text: each side as wide as the run hidden past it, up to `fade`.
export function edgeFades(shift: number, overflow: number, fade: number) {
  const clamp = (px: number) => Math.min(fade, Math.max(0, px));
  return { left: clamp(shift), right: clamp(overflow - shift) };
}

/// The line's text as one tooltip line.
function fullText(text: HTMLElement) {
  return (text.textContent ?? "").replace(/\s+/g, " ").trim();
}

/// How far a sliding text has moved left, from its computed transform.
function shiftOf(text: HTMLElement) {
  const matrix = /^matrix\(([^)]+)\)$/.exec(getComputedStyle(text).transform);
  return matrix ? -parseFloat(matrix[1].split(",")[4]) || 0 : 0;
}

type Line = { box: HTMLElement; text: HTMLElement };

/// Svelte action on the hover host. Lines are its `[data-marquee]`
/// descendants (the clipping box: overflow hidden, nowrap) whose first
/// element child is the text that moves. It marks a line that overflows with
/// `data-marquee-clipped` and writes its fades to `--marquee-fl` / `-fr`
/// (app.css draws the mask); `--marquee-fade` on the line sets the width.
export function marquee(host: HTMLElement) {
  const reduce = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
  let lines: Line[] = [];
  let hovering = false;
  let pending: ReturnType<typeof setTimeout> | undefined;
  let frame = 0;

  // Re-measure when a line's box or text changes size (a resize, a new
  // track's title, the web font arriving) and re-collect when lines come or
  // go: event-driven, so a host at rest does no work.
  const sizes = typeof ResizeObserver === "function" ? new ResizeObserver(() => measure()) : null;
  const edits = typeof MutationObserver === "function" ? new MutationObserver(() => refresh()) : null;

  const overflowOf = (box: HTMLElement) => box.scrollWidth - box.clientWidth;
  const fadeOf = (box: HTMLElement) =>
    parseFloat(getComputedStyle(box).getPropertyValue("--marquee-fade")) || DEFAULT_FADE_PX;
  const moving = (text: HTMLElement) => typeof text.getAnimations === "function" && text.getAnimations().length > 0;

  function setFades(box: HTMLElement, left: number, right: number) {
    box.style.setProperty("--marquee-fl", `${left}px`);
    box.style.setProperty("--marquee-fr", `${right}px`);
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

  function collect() {
    return [...host.querySelectorAll<HTMLElement>("[data-marquee]")]
      .map((box) => ({ box, text: box.firstElementChild as HTMLElement | null }))
      .filter((line): line is Line => line.text !== null);
  }

  /// At rest: which lines overflow, their tooltips, and a fade on the right.
  function measure() {
    for (const { box, text } of lines) {
      const clipped = overflowOf(box) >= MIN_OVERFLOW_PX;
      setTooltip(box, clipped ? fullText(text) : null);
      if (clipped) box.dataset.marqueeClipped = "";
      else delete box.dataset.marqueeClipped;
      if (!moving(text)) setFades(box, 0, clipped ? fadeOf(box) : 0);
    }
  }

  function refresh() {
    sizes?.disconnect();
    lines = collect();
    for (const { box, text } of lines) {
      sizes?.observe(box);
      sizes?.observe(text);
    }
    measure();
    // New text under a resting pointer slides from the start.
    if (hovering) start();
  }

  /// While anything moves (a pass or the ease home), each fade follows the
  /// text; the loop ends itself, and settles the rest fades, once all stop.
  function follow() {
    if (typeof requestAnimationFrame !== "function") return;
    cancelAnimationFrame(frame);
    const tick = () => {
      let any = false;
      for (const { box, text } of lines) {
        if (!moving(text)) continue;
        any = true;
        const { left, right } = edgeFades(shiftOf(text), overflowOf(box), fadeOf(box));
        setFades(box, left, right);
      }
      if (any) frame = requestAnimationFrame(tick);
      else {
        frame = 0;
        measure();
      }
    };
    frame = requestAnimationFrame(tick);
  }

  function slide(text: HTMLElement, overflow: number) {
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
    hovering = true;
    clearTimeout(pending);
    for (const { text } of lines) {
      if (typeof text.getAnimations === "function") for (const running of text.getAnimations()) running.cancel();
    }
    measure();
    if (reduce()) return;
    const sliding = lines
      .map(({ box, text }) => ({ text, overflow: overflowOf(box) }))
      .filter(({ text, overflow }) => overflow >= MIN_OVERFLOW_PX && typeof text.animate === "function");
    if (sliding.length === 0) return;
    pending = setTimeout(() => {
      pending = undefined;
      for (const { text, overflow } of sliding) slide(text, overflow);
      follow();
    }, MARQUEE_START_MS);
  }

  function stop() {
    hovering = false;
    clearTimeout(pending);
    pending = undefined;
    let homing = false;
    for (const { text } of lines) {
      if (!moving(text)) continue;
      const from = getComputedStyle(text).transform;
      for (const animation of text.getAnimations()) animation.cancel();
      const home = text.animate([{ transform: from === "none" ? "translateX(0)" : from }, { transform: "translateX(0)" }], {
        duration: 350,
        easing: "ease-out",
      });
      home.onfinish = () => measure();
      homing = true;
    }
    if (homing) follow();
  }

  refresh();
  edits?.observe(host, { childList: true, subtree: true, characterData: true });
  host.addEventListener("pointerenter", start);
  host.addEventListener("pointerleave", stop);
  return {
    destroy() {
      clearTimeout(pending);
      if (frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
      sizes?.disconnect();
      edits?.disconnect();
      host.removeEventListener("pointerenter", start);
      host.removeEventListener("pointerleave", stop);
    },
  };
}
