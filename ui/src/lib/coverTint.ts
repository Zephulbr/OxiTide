import { api } from "./api";
import { hexToOklch } from "./rack/lamp";
import { refSource, type ArtRef } from "./refs";

/// A card's own cover colour for the hover tint. Fetched through the same cached
/// `analyze_cover` pipeline as dynamic colour and kept for the session. Cards
/// prefetch it as they scroll into view (a few at a time, so a page full of
/// covers never floods the backend); a hover that beats the prefetch is
/// `urgent` and skips the queue. TIDAL CDN art is analysed, and a `local:`
/// cover when the caller asks for it (`local`, the mix card and `MediaCard`):
/// anything else, full-URL artwork (some mix images) included, resolves to
/// `null` and the card falls back to the accent tint.

type Analyze = (art: ArtRef, theme: "dark" | "light") => Promise<{ primary: string }>;

const MAX_PARALLEL = 3;

const done = new Map<string, string>();
const inflight = new Map<string, Promise<string | null>>();
let active = 0;
const waiting: (() => void)[] = [];

export function clearCoverTints() {
  done.clear();
  inflight.clear();
}

async function queued<T>(run: () => Promise<T>): Promise<T> {
  if (active >= MAX_PARALLEL) await new Promise<void>((resolve) => waiting.push(resolve));
  active += 1;
  try {
    return await run();
  } finally {
    active -= 1;
    waiting.shift()?.();
  }
}

/// How far apart two colours may be, as the straight-line distance in OKLab
/// (ΔEok), and still count as one: about a 40° turn of hue at the chroma cover
/// palettes usually have (0.12).
export const TINT_GROUP_DISTANCE = 0.08;

function oklab(hex: string): [number, number, number] | null {
  const lch = hexToOklch(hex);
  if (!lch) return null;
  const [l, c, h] = lch;
  const radians = (h * Math.PI) / 180;
  return [l, c * Math.cos(radians), c * Math.sin(radians)];
}

/// The most common colour of several covers (the mix card's tint). Each colour's
/// group is every colour within `TINT_GROUP_DISTANCE` of it, itself included;
/// the largest group wins and the answer is the colour it formed around. A tie
/// goes to the first in order. Missing and unreadable colours are left out;
/// `null` when none is left.
export function commonTint(colors: readonly (string | null | undefined)[]): string | null {
  const readable = colors.flatMap((color) => {
    const lab = color ? oklab(color) : null;
    return color && lab ? [{ color, lab }] : [];
  });
  let best: string | null = null;
  let largest = 0;
  for (const { color, lab } of readable) {
    const size = readable.filter(
      (other) => Math.hypot(lab[0] - other.lab[0], lab[1] - other.lab[1], lab[2] - other.lab[2]) <= TINT_GROUP_DISTANCE,
    ).length;
    if (size > largest) {
      best = color;
      largest = size;
    }
  }
  return best;
}

export function coverTint(
  art: ArtRef | null | undefined,
  theme: "dark" | "light",
  options: { analyze?: Analyze; urgent?: boolean; local?: boolean } = {},
): Promise<string | null> {
  const source = art ? refSource(art) : null;
  if (!art || (source !== "tidal" && !(options.local && source === "local"))) return Promise.resolve(null);
  const analyze = options.analyze ?? api.analyzeCover;
  const key = `${theme}|${art}`;
  const hit = done.get(key);
  if (hit) return Promise.resolve(hit);
  let pending = inflight.get(key);
  if (!pending) {
    const run = () => analyze(art, theme);
    pending = (options.urgent ? run() : queued(run))
      .then((palette) => {
        done.set(key, palette.primary);
        return palette.primary;
      })
      // A failed analysis is not remembered, so a later hover can retry.
      .catch(() => null)
      .finally(() => inflight.delete(key));
    inflight.set(key, pending);
  }
  return pending;
}
