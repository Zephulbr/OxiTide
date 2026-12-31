/// The bottom of the phone (RM2-D10 to D12), as numbers: where the cover, the glass that comes out of it and the
/// tabs are, for how far it has all made room for the page. Pure. Ported from the mock-up
/// (`ui/design/phone/reference-mockup.html`, `place` and `paint`).
///
/// `y` counts from the screen's lowest edge upwards into the negative, so a browser's address bar that comes and
/// goes moves nothing here.

export const COVER = 76;
/// The cover that stays, and the glass round it.
export const LONE = 56;
export const RIM = 5;
/// From the cover that stays to the screen's edge. The phone takes a swipe that starts within some 30 px of the edge
/// as Back (the owner's: at 29, not at 31), so nearly all of the cover is further in.
export const EDGE = 26;
export const PILL = { width: 274, height: 60, pad: 4, tab: 88 };
export const GAP = 10;
export const RADIUS = 14;
/// The small player grows no wider.
const WIDEST = 520;

export const clamp = (v: number, low = 0, high = 1) => Math.min(high, Math.max(low, v));
export const lerp = (a: number, b: number, u: number) => a + (b - a) * u;
/// Smoothstep: 0 up to `a`, 1 from `b`.
export const smooth = (a: number, b: number, x: number) => {
  const u = clamp((x - a) / (b - a));
  return u * u * (3 - 2 * u);
};

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
}

export interface Bottom {
  cover: { x: number; y: number; size: number; radius: number };
  /// The glass: beside the cover, and at last only a rim round it.
  glass: Box;
  /// Title and keys. They stay where they are and the cover passes over them.
  text: { x: number; y: number; width: number; height: number; indent: number };
  /// The cover's size against its full one.
  scale: number;
  /// How far the cover has crossed, from the left.
  crossed: number;
  /// 1 when the tabs have sunk and the glass is in.
  sunk: number;
  /// 1 when only the cover is left.
  lone: number;
  /// How much of the bottom a message has to keep clear of.
  clear: number;
}

export interface BottomAt {
  /// How far it has made room.
  away: number;
  /// How far the glass has come out of the cover; 0 only at first sight.
  out?: number;
  /// 1 for a sleeve, 0 for a record.
  square?: number;
  /// How far a finger has pulled the cover that stays, sideways.
  nudge?: number;
}

export function bottom(width: number, { away, out = 1, square = 0, nudge = 0 }: BottomAt): Bottom {
  const side = Math.max(GAP, (width - WIDEST) / 2);
  const full = width - 2 * side - 1;
  const crossing = smooth(0.2, 1, away);
  const size = lerp(COVER, LONE, crossing);
  const scale = size / COVER;
  const rimmed = smooth(0.5, 1, away);
  const rim = RIM * rimmed;
  const y = lerp(-(2 * GAP + PILL.height + COVER), -(GAP + RIM + LONE), crossing);
  const sunk = smooth(0, 0.75, away);
  const lone = smooth(0.4, 1, away);
  const radius = RADIUS * scale;
  const glassWidth = lerp(full, size - 1, sunk) + rimmed * (2 * RIM + 1);
  const inset = Math.max(0, EDGE - RIM - side) * sunk;
  const glassX = width - side - inset - glassWidth + nudge * lone;
  const coverX = glassX - 1 + rimmed * (RIM + 1);
  const height = size + 2 * rim;
  return {
    cover: { x: coverX, y, size, radius: lerp(radius, size / 2, lone * (1 - square)) },
    glass: {
      x: glassX,
      y: y - rim,
      width: glassWidth - (1 - out) * (full - size + 1),
      height,
      radius: lerp(radius, lerp(height / 2, radius + rim, square), lone),
    },
    text: { x: side + 1, y, width: full, height: size, indent: size + 12 },
    scale,
    crossed: coverX - side,
    sunk,
    lone,
    clear: lerp(3 * GAP + PILL.height + COVER + 4, 2 * GAP + LONE + 2 * RIM + 2, away),
  };
}

/// Explore's search bar (RM2-D24): how high it is, over the small player and beside the cover that stays.
const SEARCH = { high: 52, low: LONE };

/// Where it is for how far the bottom has made room. With nothing playing there is no cover: it lies right over the
/// tabs, and goes down to the edge itself. `tight` is 1 when only the source in use has room, `full` how wide it is
/// at most.
export function searchAt(width: number, away: number, empty: boolean): Omit<Box, "radius"> & { full: number; tight: number } {
  const side = Math.max(GAP, (width - WIDEST) / 2);
  const full = width - 2 * side;
  const tight = smooth(0.1, 0.75, away);
  const down = smooth(0.4, 1, away);
  const over = 2 * GAP + PILL.height + (empty ? 0 : COVER + GAP) + SEARCH.high;
  const under = empty ? GAP + SEARCH.low : GAP + RIM + LONE;
  const beside = empty ? full : bottom(width, { away: 1 }).glass.x - GAP - side;
  return {
    x: side,
    y: -lerp(over, under, down),
    width: lerp(full, beside, tight),
    height: lerp(SEARCH.high, SEARCH.low, down),
    full,
    tight,
  };
}

/// A page's own keys (`KeyBar.svelte`) in the same place: as wide as they are, at the right end, where the thumb is;
/// all of it for as far as their search is `open`.
export function keysAt(width: number, away: number, empty: boolean, content: number, open: number): Omit<Box, "radius"> {
  const box = searchAt(width, away, empty);
  const wide = lerp(Math.min(content, box.width), box.width, open);
  return { x: box.x + box.width - wide, y: box.y, width: wide, height: box.height };
}

/// The player on its way from the small one (`from`, in the screen's own px) to the whole screen, for how far it
/// is open. As what `clip-path: inset()` takes.
export function playerFrame(from: Box, width: number, height: number, open: number) {
  const wide = smooth(0, 0.5, open);
  return {
    top: lerp(from.y, 0, open),
    right: lerp(width - from.x - from.width, 0, wide),
    bottom: lerp(height - from.y - from.height, 0, open),
    left: lerp(from.x, 0, wide),
    radius: lerp(from.radius, 26, smooth(0, 0.3, open)) * (1 - smooth(0.7, 1, open)),
  };
}

/// A place for the cover: its middle, from the screen's top left corner, and how wide it is.
export interface Spot {
  x: number;
  y: number;
  size: number;
}

export interface CoverMoves {
  /// How far the player is open, and the queue or the lyrics in it.
  open: number;
  up: number;
  /// 1 for a sleeve, 0 for a record.
  square: number;
  /// 1 when only the cover is left at the bottom.
  lone: number;
  /// How far a swipe or a new track has it off its place, sideways.
  slid?: number;
  /// How far a paused sleeve has stepped back.
  back?: number;
}

/// The one cover there is, on its way from the small player (`small`, `corners` in % of its size) to the player's
/// big one (`deck`), and from there to where it is small over the queue (`parked`). `disc` is how much of a record
/// it is by now: at 1 it can turn.
export function coverAt(small: Spot, corners: number, deck: Spot, parked: Spot, moves: CoverMoves) {
  const { open, up, square, lone, slid = 0, back = 0 } = moves;
  const step = 1 - 0.055 * square * back * smooth(0.6, 1, open) * (1 - up);
  const big = lerp(50, lerp(1.3, 11.5, up), square);
  return {
    x: lerp(small.x, lerp(deck.x, parked.x, up), open) + slid * smooth(0.3, 0.7, open),
    y: lerp(small.y, lerp(deck.y, parked.y, up), open),
    size: lerp(small.size, lerp(deck.size, parked.size, up) * step, open),
    corners: lerp(corners, big, smooth(0, 0.7, open)),
    disc: (1 - square) * Math.max(lone, smooth(0, 1, open)),
  };
}

/// The small player's lit upper edge, from the cover to round its far corner: the progress runs along it.
export function edgePath(b: Bottom): string {
  const radius = RADIUS * b.scale;
  const { width } = b.text;
  const start = b.cover.size - 1 - 8 * b.scale;
  return `M${start.toFixed(1)} 1.25H${(width - radius).toFixed(1)}A${(radius - 1.25).toFixed(1)} ${(radius - 1.25).toFixed(1)} 0 0 1 ${(width - 1.25).toFixed(1)} ${radius.toFixed(1)}`;
}

/// The progress round the cover that stays, in a box of 66: a ring for a record, the rim's own shape for a sleeve.
export function ringPath(square: boolean): string {
  const near = 1.25;
  const far = LONE + 2 * RIM - near;
  const mid = (LONE + 2 * RIM) / 2;
  if (!square) return `M${mid} ${near}A${mid - near} ${mid - near} 0 1 1 ${mid - 0.01} ${near}`;
  const r = (RADIUS * LONE) / COVER + RIM - near;
  const turn = (x: number, y: number) => `A${r} ${r} 0 0 1 ${x} ${y}`;
  return (
    `M${mid} ${near}H${far - r}${turn(far, near + r)}V${far - r}${turn(far - r, far)}` +
    `H${near + r}${turn(near, far - r)}V${near + r}${turn(near + r, near)}Z`
  );
}

/// How far a pull on the cover that stays moves it, and how far the record rolls with it. There is less room
/// towards the screen's edge, so it goes less far that way.
export function tug(dx: number): { nudge: number; roll: number } {
  const pull = Math.sign(dx) * (1 - Math.exp(-Math.abs(dx) / 34));
  return { nudge: pull * (pull > 0 ? 14 : 26), roll: pull * 53 };
}

/// How bright a cover's glow in the glass may be, for the luminance of its brightest part (`ceiling_l`), so that
/// the title on it stays readable: a white sleeve is held down most.
export function glowFor(ceiling: number | undefined): number {
  if (ceiling === undefined) return 0.6;
  return Math.min(1, (0.108 / Math.max(0.02, ceiling)) ** 0.4545);
}
