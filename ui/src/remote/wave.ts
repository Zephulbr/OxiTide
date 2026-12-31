import { clamp, smooth } from "./dock";

/// The seek line (RM2-D20): flat, and under a finger it lifts and ripples, evenly to both sides, like a string that
/// is held at its ends. Pure.

/// Where the flat line is, from the top of its drawing.
export const LINE_Y = 18;
const HIGH = 15;

/// How high the line is at `x`. `swell` is how far it has risen: 0 is flat, below that it swings back.
export function waveY(x: number, finger: number, swell: number, width: number): number {
  const d = x - finger;
  const ends = smooth(0, 30, Math.min(x, width - x));
  return LINE_Y - swell * HIGH * Math.cos((d * Math.PI) / 31) * Math.exp(-((d / 60) ** 2)) * ends;
}

export function wavePath(width: number, finger: number, swell: number): string {
  let d = `M0 ${LINE_Y}`;
  if (Math.abs(swell) < 0.004) return `${d}H${width}`;
  for (let x = 2; x <= width; x += 3) d += `L${x} ${waveY(x, finger, swell, width).toFixed(2)}`;
  return d;
}

/// How it settles once the finger is gone, from 1 at `u` 0 to flat at 1.
export function settling(u: number): number {
  return Math.exp(-4.6 * u) * Math.cos(4 * Math.PI * u) * (1 - u);
}

/// The time under a finger at `x` of a line `width` long.
export function timeAt(x: number, width: number, durationMs: number): number {
  return width > 0 ? Math.round(clamp(x / width) * durationMs) : 0;
}
