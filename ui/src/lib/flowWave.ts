import type { LocalSoundMixBand } from "./api";

/// The picture on a flow mix's cover: one wave per band, long and low for calm, short and tall
/// for lively. The wave itself is the nearest ridge, and the same wave runs back behind it as
/// hills that shrink, rise and slide sideways, as they would with distance. Pure numbers for
/// `FlowCover.svelte`, in a 160 × 160 box.

export const FLOW_BOX = 160;

export interface Hill {
  /// Its outline, as an SVG path that crosses the box from side to side.
  line: string;
  /// The same outline closed below the box: everything the hill hides.
  body: string;
  /// How near: 0 is the farthest hill, 1 the nearest.
  near: number;
  /// The heights its shading runs between: the top of its crests, the foot of its valleys.
  crest: number;
  foot: number;
}

interface Wave {
  /// The ridge's wavelength, its swing, and how much that swing itself comes and goes.
  length: number;
  swing: number;
  swell: number;
  /// Where the ridge sits, and where the farthest hill does.
  ridge: number;
  horizon: number;
}

const WAVES: Record<LocalSoundMixBand, Wave> = {
  calm: { length: 118, swing: 11, swell: 0.15, ridge: 84, horizon: 34 },
  steady: { length: 56, swing: 19, swell: 0.2, ridge: 80, horizon: 34 },
  lively: { length: 25, swing: 31, swell: 0.45, ridge: 79, horizon: 36 },
};

const HILLS = 9;
/// How far the nearest hill sits above the ridge, so its line stays clear of it.
const GAP = 9;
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

/// The wave at one depth: `scale` 1 is the ridge, `y` its middle, `shift` how far along it starts.
function hill(wave: Wave, scale: number, swing: number, y: number, shift: number, near: number): Hill {
  // Calm and steady waves shorten with distance; lively ones are too tight to.
  const squeeze = wave.length < 40 ? 1 : scale;
  const step = (wave.length * squeeze) / POINTS_PER_WAVE;
  const points: [number, number][] = [];
  for (let x = -BLEED; x < FLOW_BOX + BLEED + step; x += step) {
    const along = (x - FLOW_BOX / 2) / squeeze + FLOW_BOX / 2;
    const breath = 1 - wave.swell + wave.swell * Math.sin((along / FLOW_BOX) * Math.PI * 3 + 0.6);
    points.push([x, y - Math.sin((along / wave.length) * 2 * Math.PI + shift) * swing * breath]);
  }
  const line = smooth(points);
  const floor = FLOW_BOX + BLEED;
  return {
    line,
    body: `${line}V${floor}H${-BLEED}Z`,
    near,
    crest: round(y - swing),
    foot: round(y + swing + BLEED),
  };
}

function draw(wave: Wave): Hill[] {
  const hills: Hill[] = [];
  for (let i = 0; i < HILLS; i += 1) {
    const near = i / (HILLS - 1);
    const scale = 0.42 + 0.5 * near ** 1.25;
    // The rows close up towards the horizon.
    const y = wave.horizon + (wave.ridge - GAP - wave.horizon) * near ** 1.45;
    hills.push(hill(wave, scale, wave.swing * 0.8 * scale, y, 2.6 * (1 - near), near));
  }
  hills.push(hill(wave, 1, wave.swing, wave.ridge, 0, 1));
  return hills;
}

const drawn = new Map<LocalSoundMixBand, Hill[]>();

/// A band's hills, farthest first; the last is the ridge. The same every time, so drawn once.
export function flowHills(band: LocalSoundMixBand): readonly Hill[] {
  let hills = drawn.get(band);
  if (!hills) {
    hills = draw(WAVES[band]);
    drawn.set(band, hills);
  }
  return hills;
}
