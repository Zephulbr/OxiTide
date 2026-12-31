import { clamp } from "./dock";

/// How bright a cover may be where text stands on its colours: in the room behind the pages, and in the glass beside it.

export type Room = "dark" | "light";

/// What the PC lays over a cover before it measures it (`scrim` and `bg` in `palette.rs`): how much, and its tone.
const VEILS: Record<Room, readonly [number, number]> = { dark: [0.55, 0.074], light: [0.84, 0.946] };

/// The tone of a cover's own hardest end for text, from 0 (black) to 1 (white): its brightest tenth in the dark room,
/// its darkest in the light one. `ceiling` is the PC's `ceiling_l`, a luminance measured through the room's veil.
export function hardest(ceiling: number, room: Room): number {
  const [share, veil] = VEILS[room];
  const tone = ceiling <= 0.0031308 ? ceiling * 12.92 : 1.055 * ceiling ** (1 / 2.4) - 0.055;
  return clamp((tone - share * veil) / (1 - share));
}

/// How far the dark room holds a cover down: one that is pale up to the middle, others not at all. The light room's
/// scrim is thick enough for a black one.
export function lightFor(tone: number | undefined, room: Room): number {
  return room === "light" || tone === undefined ? 1 : Math.min(1, 0.47 / Math.max(0.2, tone));
}

/// How a cover's colours glow in the glass beside it, so that the title on them stays readable. In the dark a pale
/// cover is dimmed (`light`), a white one most. In the light a dark one is laid on thinner (`strength`), a black one
/// most: made brighter it would turn grey.
export function glowFor(tone: number | undefined, room: Room): { light: number; strength: number } {
  if (room === "dark") return { light: tone === undefined ? 0.6 : Math.min(1, 0.364 / Math.max(0.17, tone)), strength: 0.86 };
  return { light: 1, strength: tone === undefined ? 0.32 : Math.min(0.86, 0.3 / Math.max(0.17, 0.95 - tone)) };
}
