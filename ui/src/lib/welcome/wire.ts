// The line from a lit step to the part of the app it is about, ending in an open arrow. Pure
// geometry in the screen's own pixels; `Welcome.svelte` measures and draws.

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/// How the line reaches its part:
/// - `side`: from the words' side, whichever that is;
/// - `above`: down onto a part of the player bar, or of the page below the words;
/// - `below`: under the button beside it, then up (the plus, which has one between it and the words);
/// - `around`: down past the open output menu, then along the player bar;
/// - `under`: down beside the words, between them and the sidebar, to the page's part below them.
export type Arrival = "side" | "above" | "below" | "around" | "under";

export interface WireInput {
  target: Box;
  /// The lit step's first and last line of text (one and the same unless it wraps).
  first: Box;
  last: Box;
  /// Right of every step's text: the line clears it before it turns.
  clear: number;
  /// The open menu's left edge (`around` only).
  menuLeft?: number;
  arrival?: Arrival;
}

export interface Wire {
  path: string;
  arrow: string;
}

type Point = readonly [number, number];
type Cubic = readonly [Point, Point, Point, Point];

/// From the text to the line's start, and from the part to its ring.
const GAP = 14;
const ARROW = 8.5;
const ARROW_SPREAD = 0.66;

const round = (n: number) => Math.round(n * 10) / 10;
const at = (p: Point) => `${round(p[0])} ${round(p[1])}`;

function pointOn([a, b, c, d]: Cubic, t: number): Point {
  const u = 1 - t;
  const mix = (i: 0 | 1) => u * u * u * a[i] + 3 * u * u * t * b[i] + 3 * u * t * t * c[i] + t * t * t * d[i];
  return [mix(0), mix(1)];
}

/// The arrow, turned the way the curve arrives: along its last few pixels, not its exact end
/// tangent, so it sits on the line even where the line bends right before its part.
function arrowFor(curve: Cubic): string {
  const [x, y] = curve[3];
  let back = curve[0];
  for (let t = 0.99; t >= 0; t -= 0.01) {
    back = pointOn(curve, t);
    if (Math.hypot(x - back[0], y - back[1]) >= ARROW) break;
  }
  const turn = Math.atan2(y - back[1], x - back[0]);
  const arm = (by: number): Point => [x - ARROW * Math.cos(turn + by), y - ARROW * Math.sin(turn + by)];
  return `M${at(arm(ARROW_SPREAD))} L${at([x, y])} L${at(arm(-ARROW_SPREAD))}`;
}

function build(start: string, curve: Cubic): Wire {
  const [, b, c, d] = curve;
  return { path: `${start} C${at(b)} ${at(c)} ${at(d)}`, arrow: arrowFor(curve) };
}

export function wire({ target, first, last, clear, menuLeft = 0, arrival = "side" }: WireInput): Wire {
  const midY = target.y + target.h / 2;
  const right = target.x + target.w;

  if (arrival === "under") {
    const from: Point = [first.x - GAP, first.y + first.h / 2];
    const x = from[0] - 20;
    const to: Point = [target.x - 1, target.y + Math.min(target.h / 2, 64)];
    const bend: Point = [x, to[1] - 42];
    const start = `M${at(from)} Q${at([x, from[1]])} ${at([x, from[1] + 18])} V${round(bend[1])}`;
    return build(start, [bend, [x, to[1] - 8], [x + 6, to[1]], to]);
  }

  // The words are right of the part: the sidebar's pages.
  if (right < first.x) {
    const from: Point = [first.x - GAP, first.y + first.h / 2];
    if (arrival === "below") {
      const x = target.x + target.w / 2;
      const y = target.y + target.h + 1;
      const low = y + 16;
      const turn: Point = [x + 16, low];
      const start = `M${at(from)} C${at([from[0] - 46, from[1]])} ${at([x + 70, low])} ${at(turn)}`;
      // The quarter turn up, written as a cubic so the arrow reads its end.
      return build(start, [turn, [x + 16 / 3, low], [x, low - 16 / 3], [x, y]]);
    }
    const to: Point = [right + 1, midY];
    const pull = Math.max(24, (from[0] - to[0]) * 0.55);
    return build(`M${at(from)}`, [from, [from[0] - pull, from[1]], [to[0] + pull, to[1]], to]);
  }

  const from: Point = [last.x + last.w + GAP, last.y + last.h / 2];

  if (arrival === "above") {
    const to: Point = [target.x + target.w / 2, target.y - 1];
    // The words reach over the part: straight down from under them.
    if (to[0] < from[0] + 24) {
      const top: Point = [to[0], last.y + last.h + 6];
      const third = (to[1] - top[1]) / 3;
      return build(`M${at(top)}`, [top, [to[0], top[1] + third], [to[0], to[1] - third], to]);
    }
    const bend: Point = [Math.max(from[0], Math.min(clear, to[0] - 60)), from[1]];
    return build(`M${at(from)} H${round(bend[0])}`, [bend, [to[0] - 20, from[1]], [to[0], from[1] + 50], to]);
  }

  if (arrival === "around") {
    const to: Point = [target.x - 1, midY];
    const x = Math.max(from[0] + 16, Math.max(clear + 8, (clear + menuLeft) / 2));
    const bend: Point = [x, to[1] - 74];
    const start = `M${at(from)} H${round(x - 16)} Q${at([x, from[1]])} ${at([x, from[1] + 16])} V${round(bend[1])}`;
    return build(start, [bend, [x, to[1]], [x + 60, to[1]], to]);
  }

  const to: Point = [target.x - 1, midY];
  const bend: Point = [Math.max(from[0], Math.min(clear, to[0] - 40)), from[1]];
  const pull = (to[0] - bend[0]) * 0.6;
  return build(`M${at(from)} H${round(bend[0])}`, [bend, [bend[0] + pull, from[1]], [to[0] - pull, to[1]], to]);
}
