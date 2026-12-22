import type { LocalSoundMixBand } from "./api";

/// The picture on a flow mix's cover: one wave per band, long and low for calm, short and tall
/// for lively, repeated into the distance as a landscape. Each row shrinks, rises and slides
/// sideways as it goes back, and hides what is behind it. Pure numbers for `FlowCover.svelte`,
/// in a 160 × 160 box.

export const FLOW_BOX = 160;

export interface Hill {
  /// Its outline, as an SVG path that crosses the box from side to side.
  line: string;
  /// The same outline closed below the box: everything the hill hides.
  body: string;
  /// How near: 0 is the farthest hill, 1 the nearest.
  near: number;
}

interface Wave {
  /// The nearest hill's wavelength, its swing, and how much that swing itself comes and goes.
  length: number;
  swing: number;
  swell: number;
}

const WAVES: Record<LocalSoundMixBand, Wave> = {
  calm: { length: 118, swing: 10.1, swell: 0.15 },
  steady: { length: 56, swing: 14.8, swell: 0.2 },
  lively: { length: 27, swing: 22.6, swell: 0.42 },
};

const HILLS = 11;
/// The middle of the farthest hill, and of the nearest.
const HORIZON = 34;
const FRONT = 94;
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

/// The wave at one depth.
function hill(wave: Wave, near: number): Hill {
  const scale = 0.42 + 0.58 * near ** 1.25;
  // The rows close up towards the horizon.
  const y = HORIZON + (FRONT - HORIZON) * near ** 1.5;
  const shift = 2.6 * (1 - near);
  // Calm and steady waves shorten with distance; lively ones are too tight to.
  const squeeze = wave.length < 40 ? 1 : scale;
  const step = (wave.length * squeeze) / POINTS_PER_WAVE;
  const points: [number, number][] = [];
  for (let x = -BLEED; x < FLOW_BOX + BLEED + step; x += step) {
    const along = (x - FLOW_BOX / 2) / squeeze + FLOW_BOX / 2;
    const breath = 1 - wave.swell + wave.swell * Math.sin((along / FLOW_BOX) * Math.PI * 3 + 0.6);
    points.push([x, y - Math.sin((along / wave.length) * 2 * Math.PI + shift) * wave.swing * scale * breath]);
  }
  const line = smooth(points);
  return { line, body: `${line}V${FLOW_BOX + BLEED}H${-BLEED}Z`, near };
}

const drawn = new Map<LocalSoundMixBand, Hill[]>();

/// A band's hills, farthest first. The same every time, so each is drawn once.
export function flowHills(band: LocalSoundMixBand): readonly Hill[] {
  let hills = drawn.get(band);
  if (!hills) {
    hills = Array.from({ length: HILLS }, (_, i) => hill(WAVES[band], i / (HILLS - 1)));
    drawn.set(band, hills);
  }
  return hills;
}
