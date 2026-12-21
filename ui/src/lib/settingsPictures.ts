import type { ReplayGainMode } from "./api";

/// The numbers behind two of Settings' pictures (SP-D8): what ReplayGain does to loudness, and
/// how long two tracks overlap. The components only draw them.

/// Six tracks' loudness, 0 to 1: a loud album, then a quiet one, three tracks each.
const RAW = [0.96, 0.78, 0.9, 0.5, 0.66, 0.4];
export const LEVEL_ALBUM = 3;
const TARGET = 0.6;

/// The bars' heights in a mode. Off leaves them; Track brings every track to one level; Album
/// moves each album to it as a whole, so the steps between its tracks stay.
export function levelBars(mode: ReplayGainMode): number[] {
  if (mode === "off") return [...RAW];
  if (mode === "track") return RAW.map(() => TARGET);
  return RAW.map((level, i) => {
    const start = Math.floor(i / LEVEL_ALBUM) * LEVEL_ALBUM;
    const album = RAW.slice(start, start + LEVEL_ALBUM);
    const mean = album.reduce((sum, one) => sum + one, 0) / album.length;
    return level - mean + TARGET;
  });
}

/// The crossfade picture's box, and how much of it a second of overlap takes.
export const FADE_BOX = { width: 520, height: 60 };
const FADE_PX_PER_S = 16;
const FADE_TOP = 6;
const FADE_BOTTOM = 54;
const FADE_STEPS = 24;

/// Two tracks' loudness as closed SVG paths: the first ends as the second begins, over
/// `durationMs`, with the engine's equal-power curves (cosine out, sine in). At 0 they meet in a
/// straight cut.
export function crossfadePaths(durationMs: number): { out: string; into: string } {
  const middle = FADE_BOX.width / 2;
  const overlap = (Math.max(0, durationMs) / 1000) * FADE_PX_PER_S;
  const curve = (level: (u: number) => number) => {
    const points: string[] = [];
    for (let step = 0; step <= FADE_STEPS; step++) {
      const u = step / FADE_STEPS;
      const x = middle - overlap / 2 + u * overlap;
      const y = FADE_BOTTOM - level(u) * (FADE_BOTTOM - FADE_TOP);
      points.push(`${x.toFixed(1)} ${y.toFixed(1)}`);
    }
    return points.join("L");
  };
  const left = 2;
  const right = FADE_BOX.width - 2;
  return {
    out: `M${left} ${FADE_BOTTOM}L${left} ${FADE_TOP}L${curve((u) => Math.cos((u * Math.PI) / 2))}Z`,
    into: `M${curve((u) => Math.sin((u * Math.PI) / 2))}L${right} ${FADE_TOP}L${right} ${FADE_BOTTOM}Z`,
  };
}