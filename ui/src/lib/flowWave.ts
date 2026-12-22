import type { LocalSoundMixBand } from "./api";

/// The lines on a flow mix's cover: one wave per band, long and low for calm, short and tall
/// for lively, drawn as three round cords one behind the other. The nearest is the thickest,
/// has the widest swing and sits lowest; the ones behind shrink and rise, as they would with
/// distance. Pure numbers for `FlowCover.svelte`, in a 160 × 160 box.

export const FLOW_BOX = 160;

export interface Cord {
  /// The line, as an SVG path.
  path: string;
  width: number;
  /// How near: 1 is in front, smaller is farther away.
  scale: number;
}

interface Shape {
  /// The nearest wave's length, its swing, and how much that swing itself comes and goes.
  length: number;
  swing: number;
  swell: number;
  width: number;
  /// Each cord, farthest first: how far along its wave it starts, its scale and its height.
  cords: readonly { shift: number; scale: number; y: number }[];
}

const SHAPES: Record<LocalSoundMixBand, Shape> = {
  calm: {
    length: 118,
    swing: 13,
    swell: 0.15,
    width: 9,
    cords: [
      { shift: 2.9, scale: 0.55, y: 40 },
      { shift: 1.5, scale: 0.76, y: 53 },
      { shift: 0, scale: 1, y: 71 },
    ],
  },
  steady: {
    length: 56,
    swing: 19,
    swell: 0.2,
    width: 7.5,
    cords: [
      { shift: 2.4, scale: 0.55, y: 40 },
      { shift: 1.2, scale: 0.76, y: 52 },
      { shift: 0, scale: 1, y: 68 },
    ],
  },
  lively: {
    length: 27,
    swing: 29,
    swell: 0.42,
    width: 6,
    cords: [
      { shift: 1.5, scale: 0.55, y: 42 },
      { shift: 0.75, scale: 0.76, y: 53 },
      { shift: 0, scale: 1, y: 67 },
    ],
  },
};

/// Points per wave: enough for round tops, whatever its length.
const POINTS_PER_WAVE = 13;
/// How far the lines run past the box on both sides.
const BLEED = 6;

const round = (value: number) => Math.round(value * 10) / 10;

/// A smooth path through the points (Catmull-Rom as Bézier curves).
function smooth(points: readonly (readonly [number, number])[]): string {
  const at = (index: number) => points[Math.min(Math.max(index, 0), points.length - 1)];
  let path = `M${round(at(0)[0])} ${round(at(0)[1])}`;
  for (let i = 0; i < points.length - 1; i += 1) {
    const [before, from, to, after] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
    path += `C${round(from[0] + (to[0] - before[0]) / 6)} ${round(from[1] + (to[1] - before[1]) / 6)}`;
    path += ` ${round(to[0] - (after[0] - from[0]) / 6)} ${round(to[1] - (after[1] - from[1]) / 6)}`;
    path += ` ${round(to[0])} ${round(to[1])}`;
  }
  return path;
}

function draw(shape: Shape): Cord[] {
  return shape.cords.map(({ shift, scale, y }) => {
    // Calm and steady waves shorten with distance; lively ones are too tight to.
    const length = shape.length * (shape.length < 40 ? 1 : scale);
    const step = length / POINTS_PER_WAVE;
    const points: [number, number][] = [];
    for (let x = -BLEED; x <= FLOW_BOX + BLEED; x += step) {
      const along = (x - FLOW_BOX / 2) / length;
      const breath = 1 - shape.swell + shape.swell * Math.sin((x / FLOW_BOX) * Math.PI * 3 + 0.6);
      points.push([x, y - Math.sin(along * 2 * Math.PI + shift) * shape.swing * scale * breath]);
    }
    return { path: smooth(points), width: round(shape.width * scale), scale };
  });
}

const drawn = new Map<LocalSoundMixBand, Cord[]>();

/// A band's three cords, farthest first. The same every time, so each is drawn once.
export function flowCords(band: LocalSoundMixBand): readonly Cord[] {
  let cords = drawn.get(band);
  if (!cords) {
    cords = draw(SHAPES[band]);
    drawn.set(band, cords);
  }
  return cords;
}
