import { clamp } from "./dock";

/// The volume is a turn round the outer part of the big cover (RM2-D18): what counts as one, and what it adds. Pure.
/// Places are px from the cover's middle, to the right and down.

/// All of the volume, along the turn, in widths of the cover.
const ALL = 0.62;
/// Nearer to the middle than this, a finger can only swipe.
const INNER = 0.3;
/// From here outwards a turn adds no more for the same angle.
const OUTER = 0.6;
/// How far beside the cover a turn may start.
const BESIDE = 24;
/// Faster than this it is a swipe, unless the line shows that the volume is meant.
const SLOW = 0.6;

const angleOf = (x: number, y: number) => Math.atan2(x, -y);

/// Whether a place is on the cover, or at most `by` beside it.
export function onCover(x: number, y: number, size: number, square: boolean, by = 0): boolean {
  const from = square ? Math.max(Math.abs(x), Math.abs(y)) : Math.hypot(x, y);
  return from < size / 2 + by;
}

/// Whether a finger that goes down here may be about to turn.
export function canTurn(x: number, y: number, size: number, square: boolean): boolean {
  return Math.hypot(x, y) > size * INNER && onCover(x, y, size, square, BESIDE);
}

/// Whether a finger that went down at `x`, `y` and moved by `dx`, `dy` in `ms` turns: it goes round rather than in
/// or out, and it is no quick swipe. `shown`: the volume line is there.
export function isTurn(x: number, y: number, dx: number, dy: number, ms: number, shown: boolean): boolean {
  const from = Math.hypot(x, y);
  if (from === 0) return false;
  const round = Math.abs(dy * x - dx * y) / from;
  const out = Math.abs(dx * x + dy * y) / from;
  return round > 0.8 * out && (shown || Math.hypot(dx, dy) / Math.max(1, ms) < SLOW);
}

/// One turn, from where the finger was when it began.
export class Turn {
  private angle: number;

  constructor(
    private readonly size: number,
    x: number,
    y: number,
  ) {
    this.angle = angleOf(x, y);
  }

  /// The finger is at `x`, `y`: how much louder (up to 1) that is than where it was.
  to(x: number, y: number): number {
    const angle = angleOf(x, y);
    let by = angle - this.angle;
    // Over the bottom the angle jumps by a whole round.
    if (by > Math.PI) by -= 2 * Math.PI;
    if (by < -Math.PI) by += 2 * Math.PI;
    this.angle = angle;
    const arm = clamp(Math.hypot(x, y), this.size * INNER, this.size * OUTER);
    return (by * arm) / (this.size * ALL);
  }
}

/// The line round the cover, open at the bottom, where − and + are. The same from the cover's middle.
export function linePath(size: number, square: boolean): string {
  if (square) {
    const e = size / 2 + 9;
    const r = 13;
    const low = e - 42;
    return `M${-e} ${low}V${r - e}A${r} ${r} 0 0 1 ${r - e} ${-e}H${e - r}A${r} ${r} 0 0 1 ${e} ${r - e}V${low}`;
  }
  const r = size / 2 + 8;
  const end = (r * Math.SQRT1_2).toFixed(2);
  return `M-${end} ${end}A${r} ${r} 0 1 1 ${end} ${end}`;
}

/// Where + is; − is the same to the left.
export function keyPlace(size: number, square: boolean): { x: number; y: number } {
  if (square) return { x: size / 2 - 9, y: size / 2 - 7 };
  const r = size / 2 + 25;
  const angle = (142 * Math.PI) / 180;
  return { x: Math.sin(angle) * r, y: -Math.cos(angle) * r };
}
