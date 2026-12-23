import type { CoverPalette, TintColor } from "./api";
import { hexToOklch, oklchToSrgb } from "./rack/lamp";

/// The colour over Glass's window material (spec 2026-12-17, TA-D3), from the playing cover.
///
/// The cover's plain mean fails: a white cover tints white and a busy one beige, and then more
/// tint means less contrast. So the cover gives its hue, and the lightness stays near the room's.
/// A tint can only cover the desktop, never blend with it, so colour always costs some of the view.

type Theme = "dark" | "light";

/// The slider's 100 is an alpha of 80 %: above that the window looks solid.
export const TINT_SCALE = 0.8;
/// A slider position as the layer's alpha, in percent.
export const tintAlpha = (slider: number): number => Math.round(slider * TINT_SCALE);

/// Below this chroma the mean carries no usable hue, so the accent's hue stands in.
const HUE_FLOOR = 0.03;
/// Lightness and chroma of the *Cover* tint. The dark ceiling keeps muted text at 4:1 or more over
/// Acrylic at 45 % (calculated); the dark floor is the room's own lightness. Light's are first
/// guesses until its own pass.
export const COVER_RANGE = {
  dark: { l: [0.185, 0.25], c: [0.04, 0.09] },
  light: { l: [0.9, 0.95], c: [0.02, 0.05] },
} as const;

const clamp = (v: number, [lo, hi]: readonly [number, number]) => Math.min(hi, Math.max(lo, v));

const hex = (l: number, c: number, h: number) =>
  `#${oklchToSrgb(l, c, h)
    .map((v) => Math.round(v * 255).toString(16).padStart(2, "0"))
    .join("")}`;

/// The strongest colour up to `cap` at this lightness and hue that sRGB can show: past the gamut
/// the channels clip, and the colour read back no longer matches (a dark orange came out 15° off).
function pure(l: number, cap: number, h: number): string {
  let c = cap;
  for (; c > 0.02; c -= 0.005) {
    const back = hexToOklch(hex(l, c, h));
    if (back && Math.abs(back[0] - l) < 0.008 && Math.abs(back[1] - c) < 0.006) break;
  }
  return hex(l, c, h);
}

/// The cover's lightness, chroma and hue for tinting, or null for a cover with no colour at all.
function coverColor(palette: Pick<CoverPalette, "backdrop" | "primary">): [number, number, number] | null {
  const mean = hexToOklch(palette.backdrop);
  if (!mean) return null;
  if (mean[1] >= HUE_FLOOR) return mean;
  const accent = hexToOklch(palette.primary);
  return accent && accent[1] >= HUE_FLOOR ? [mean[0], 0.05, accent[2]] : null;
}

/// The tint for `kind` at `alpha` percent, or null for the room's own colour (`--bg`): the *Room*
/// choice, a cover without colour, and before any cover is known.
export function tintFor(
  kind: TintColor,
  palette: Pick<CoverPalette, "backdrop" | "primary"> | null,
  theme: Theme,
  alpha: number,
): string | null {
  if (kind === "room" || !palette) return null;
  const color = coverColor(palette);
  if (!color) return null;
  const [l, c, h] = color;
  if (kind === "cover") {
    const range = COVER_RANGE[theme];
    return pure(clamp(l, range.l), clamp(c, range.c), h);
  }
  // Vivid, a purer pigment: at a low alpha about as light as the bare material, so it adds colour
  // without darkening or brightening. It darkens as the alpha goes up, so more tint still buys
  // contrast.
  const cap = clamp(c * 2.2, [0.1, 0.16]);
  if (theme === "light") return pure(0.88, cap / 2, h);
  return pure(clamp(0.4 - ((alpha - 15) / 30) * 0.13, [0.27, 0.4]), cap, h);
}
