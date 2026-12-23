// The welcome's stack of sleeves: History's album fan (`HistoryStats.svelte`, `.fan`) at full size.
// Every length is in sleeves (1 = a sleeve's side), so CSS alone decides the size.

/// `pile` before it is dealt, `rest`, `open` under the pointer, `small` in a feature's corner.
export type Spread = "pile" | "rest" | "open" | "small";

/// How far each sleeve shows past the one in front of it: the features, then the waiting ones.
const STEP: Record<Spread, readonly [number, number]> = {
  pile: [0.03, 0.02],
  rest: [0.447, 0.12],
  open: [0.487, 0.17],
  small: [0.36, 0],
};

/// Each sleeve further back is this much smaller and dimmer (History's own steps).
const SMALLER = 0.08;
const DIMMER = 0.12;

/// The left edge of every sleeve. At rest the stack closes up around the one in front, so that one
/// never moves from under the pointer.
export function places(spread: Spread, front: number, features: number, waiting: number): number[] {
  const at = (s: Spread, i: number) => {
    const [step, waitingStep] = STEP[s];
    return i < features ? step * i : step * (features - 1) + waitingStep * (i - features + 1);
  };
  const shift = spread === "rest" ? at("open", front) - at("rest", front) : 0;
  return Array.from({ length: features + waiting }, (_, i) => at(spread, i) + shift);
}

/// The open stack's width, which the page keeps free for it.
export function stackWidth(features: number, waiting: number): number {
  return Math.max(...places("open", 0, features, waiting)) + 1;
}

/// The small stack's width in the corner.
export function cornerWidth(features: number): number {
  return places("small", 0, features, 0)[features - 1] + 1;
}

export interface Pose {
  /// 0 in front, 1 beside it, and so on.
  depth: number;
  scale: number;
  brightness: number;
  /// Sleeves scale from their left edge; the ones right of the front move over to keep their right
  /// edge in place.
  shift: number;
}

export function pose(index: number, front: number): Pose {
  const depth = Math.abs(index - front);
  const scale = 1 - depth * SMALLER;
  return { depth, scale, brightness: 1 - depth * DIMMER, shift: index > front ? 1 - scale : 0 };
}

/// The sleeve at `x`, or -1 beside the stack. Measured against where the sleeves are going, not
/// where they are on the way, so a sleeve sliding under a still pointer never flickers.
export function sleeveAt(x: number, lefts: readonly number[], front: number): number {
  const last = lefts.length - 1;
  if (x < lefts[0] || x > lefts[last] + 1) return -1;
  if (x >= lefts[front] && x <= lefts[front] + 1) return front;
  let i: number;
  if (x < lefts[front]) {
    i = front - 1;
    while (i > 0 && lefts[i] > x) i -= 1;
  } else {
    i = front + 1;
    while (i < last && lefts[i] + 1 < x) i += 1;
  }
  return i;
}
