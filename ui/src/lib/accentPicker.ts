import { hexToOklch, oklchToSrgb } from "./rack/lamp";

/// The custom accent as its two sliders and its code show it: a hue, a strength, and the
/// lightness, which only a code sets. Strength is a share of the strongest colour sRGB has at that
/// hue and lightness, so every slider position is a colour and full strength is always reachable.
export interface Picked {
  l: number;
  /// Degrees, 0 to 360.
  hue: number;
  /// Percent, 0 to 100.
  strength: number;
}

const hexOf = (l: number, c: number, h: number): string =>
  `#${oklchToSrgb(l, c, h)
    .map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0"))
    .join("")}`;

/// The largest chroma at `l` and `h` that sRGB shows without clipping.
function maxChroma(l: number, h: number): number {
  let lo = 0;
  let hi = 0.4;
  for (let i = 0; i < 12; i++) {
    const c = (lo + hi) / 2;
    const back = hexToOklch(hexOf(l, c, h));
    // Clipped channels read back as another colour.
    if (back && Math.abs(back[0] - l) < 0.01 && Math.abs(back[1] - c) < 0.01) lo = c;
    else hi = c;
  }
  return lo;
}

export function toCode({ l, hue, strength }: Picked): string {
  return hexOf(l, (maxChroma(l, hue) * strength) / 100, hue);
}

/// Below this chroma a colour has no hue to speak of.
const GREY = 0.004;

/// `code` as slider positions. A grey has no hue of its own and keeps `before`'s, so the slider
/// does not jump. Null when `code` is not a colour.
export function fromCode(code: string, before?: Picked): Picked | null {
  const clean = cleanCode(code);
  const color = clean && hexToOklch(clean);
  if (!color) return null;
  const [l, c, h] = color;
  if (c < GREY) return { l, hue: before?.hue ?? 0, strength: 0 };
  return { l, hue: Math.round(h) % 360, strength: Math.min(100, Math.round((c / maxChroma(l, h)) * 100)) };
}

/// A code as typed (`#rgb` or `#rrggbb`, the `#` optional) in its stored form, or null. Mirrors
/// `parse_color` in `palette.rs`.
export function cleanCode(code: string): string | null {
  const digits = code.trim().replace(/^#/, "").toLowerCase();
  if (/^[0-9a-f]{6}$/.test(digits)) return `#${digits}`;
  if (/^[0-9a-f]{3}$/.test(digits)) return `#${[...digits].map((d) => d + d).join("")}`;
  return null;
}
