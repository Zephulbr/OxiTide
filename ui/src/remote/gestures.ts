/// What a finger on the phone means (spec `2026-12-31-oxitide-phone-remote-2-design.md`, §5): when it
/// decides, what a move does where it started, and how far or how quick it has to be. Pure; `drags.ts`
/// feeds it from the page.

export type Axis = "x" | "y";
export type Sign = 1 | -1;

/// Movement (px) before a finger decides between sideways and up or down.
export const SLOP = 8;
/// And when the browser asks before it is that far (`Finger.settle`): more than a finger trembles.
const SLOP_ASKED = 3;
/// "Quick" is the speed over this long before the finger lifts.
export const SPEED_WINDOW_MS = 100;
/// How long a finger rests on a song before its menu opens.
export const HOLD_MS = 480;

/// One finger, from where it went down to where it is.
export class Finger {
  axis: Axis | null = null;
  /// Which way it went when it decided.
  sign: Sign = 1;
  private readonly trail: { x: number; y: number; t: number }[];
  private from: { x: number; y: number };

  constructor(
    readonly id: number,
    readonly x0: number,
    readonly y0: number,
    readonly t0: number,
  ) {
    this.trail = [{ x: x0, y: y0, t: t0 }];
    this.from = { x: x0, y: y0 };
  }

  get x(): number {
    return this.trail[this.trail.length - 1].x;
  }

  get y(): number {
    return this.trail[this.trail.length - 1].y;
  }

  /// When it was last heard of.
  get t(): number {
    return this.trail[this.trail.length - 1].t;
  }

  /// Travel since it decided: what decided does not count, so nothing jumps by it.
  get dx(): number {
    return this.axis ? this.x - this.from.x : 0;
  }

  get dy(): number {
    return this.axis ? this.y - this.from.y : 0;
  }

  /// Takes a new place. True on the one move that decides. A tie is up or down: that is the page's.
  move(x: number, y: number, t: number): boolean {
    this.trail.push({ x, y, t });
    // One place from before the window stays, so there is always something to measure from.
    while (this.trail.length > 2 && t - this.trail[1].t > SPEED_WINDOW_MS) this.trail.shift();
    return this.decide(SLOP);
  }

  /// Decides earlier than it would, where somebody has to know now. True when it did.
  settle(): boolean {
    return this.decide(SLOP_ASKED);
  }

  private decide(slop: number): boolean {
    if (this.axis) return false;
    const { x, y } = this;
    const dx = x - this.x0;
    const dy = y - this.y0;
    if (Math.hypot(dx, dy) < slop) return false;
    this.axis = Math.abs(dx) > Math.abs(dy) ? "x" : "y";
    this.sign = (this.axis === "x" ? dx : dy) < 0 ? -1 : 1;
    this.from = { x, y };
    return true;
  }

  /// px per ms over the last `SPEED_WINDOW_MS` before `t`. A finger that rested first has none.
  speed(axis: Axis, t: number): number {
    const first = this.trail.find((p) => t - p.t <= SPEED_WINDOW_MS);
    const last = this.trail[this.trail.length - 1];
    if (!first || first === last) return 0;
    return (last[axis] - first[axis]) / Math.max(1, t - first.t);
  }
}

/// Where a finger went down.
export type Zone =
  /// The small player, whole or as the cover that stays.
  | "small"
  /// Explore's search bar.
  | "search"
  /// The player's big cover and all round it, but for what follows.
  | "cover"
  /// The seek line, along which a finger seeks.
  | "seek"
  /// The tile that shows what comes next.
  | "next"
  /// What is over the open queue or lyrics: the parked cover with its keys, and the player's top.
  | "parked"
  /// The open queue or lyrics, the same with nothing above to scroll to, and the keys under them.
  | "list"
  | "listTop"
  | "listKeys"
  | "song"
  | "page";

export type Move = "skip" | "player" | "bottom" | "source" | "panel" | "pane" | "add" | "tab";

/// What a move does, or null when it is nobody's (the page scrolls, or nothing happens).
export function meaning(
  zone: Zone,
  axis: Axis,
  sign: Sign,
  /// Whether only the cover is left at the bottom, and whether this is a tab's own page.
  now: { lone: boolean; onTab: boolean },
): Move | null {
  const sideways = axis === "x";
  const down = !sideways && sign > 0;
  switch (zone) {
    case "small":
      if (sideways) return "skip";
      return !down ? "player" : now.lone ? "bottom" : null;
    case "search":
      return sideways ? "source" : null;
    case "cover":
      if (sideways) return "skip";
      return down ? "player" : "panel";
    case "seek":
      return down ? "player" : null;
    case "next":
      if (sideways) return null;
      return down ? "player" : "panel";
    case "parked":
      if (sideways) return "skip";
      return down ? "panel" : null;
    case "list":
      return sideways ? "pane" : null;
    case "listTop":
    case "listKeys":
      if (sideways) return "pane";
      return down ? "panel" : null;
    case "song":
      if (sideways && sign > 0) return "add";
      return sideways && now.onTab ? "tab" : null;
    case "page":
      return sideways && now.onTab ? "tab" : null;
  }
}

/// How far (px) or how quick (px per ms, once it is `least` px along) a swipe has to be.
export interface SwipeRule {
  far: number;
  /// To the left, when that differs.
  farLeft?: number;
  quick: number;
  least: number;
}

export const SWIPES = {
  /// The cover that stays: there is little room to the screen's edge.
  lone: { far: 12, farLeft: 20, quick: 0.35, least: 8 },
  small: { far: 44, quick: 0.45, least: 20 },
  cover: { far: 80, quick: 0.45, least: 20 },
  source: { far: 44, quick: 0.4, least: 14 },
  add: { far: 84, quick: 0.5, least: 40 },
} satisfies Record<string, SwipeRule>;

/// Tab to tab, and the queue to the lyrics, go by the page's width.
export function tabRule(width: number): SwipeRule {
  return { far: width * 0.28, quick: 0.35, least: 24 };
}

/// Which way a lifted finger went through: right, left, or 0 for back to where it was. A quick move back
/// takes the swipe back, however far it had come.
export function swiped(rule: SwipeRule, dx: number, speed: number): Sign | 0 {
  if (dx === 0) return 0;
  const sign: Sign = dx < 0 ? -1 : 1;
  const far = sign < 0 ? (rule.farLeft ?? rule.far) : rule.far;
  const along = Math.abs(dx);
  const pace = speed * sign;
  if (pace <= -rule.quick) return 0;
  return along >= far || (pace >= rule.quick && along >= rule.least) ? sign : 0;
}

/// Whether the player, or the queue in it, ends open: `at` is how far it is (0 to 1), and up is negative.
export function endsOpen(at: number, speedY: number): boolean {
  if (Math.abs(speedY) >= 0.35) return speedY < 0;
  return at > 0.5;
}

/// How far a finger goes for the queue to come all the way up, in heights of the screen.
export const PANEL_TRAVEL = 0.62;

/// How far down the cover that stays is pulled for all of the bottom to be back.
export const BOTTOM_TRAVEL = 46;

/// Whether pulling the cover that stays down brings the bottom back.
export function bottomReturns(dy: number, speedY: number): boolean {
  return dy >= 14 || speedY >= 0.3;
}

/// The scroll that puts the bottom away.
export const HIDE_TRAVEL = 120;

/// How much of the bottom has made room (0 to 1) after the page scrolled by `delta`. At the top and on a page too
/// short to need it, all of it is there. At the end it stays as it is: only scrolling up brings it back.
export function bottomAfterScroll(away: number, delta: number, y: number, room: number): number {
  if (room < 140 || y < 12) return 0;
  return Math.min(1, Math.max(0, away + delta / HIDE_TRAVEL));
}

/// Where it settles when the scrolling stops half way: on, in the direction it went, from a quarter.
export function bottomSettles(away: number, lastDelta: number): 0 | 1 {
  return lastDelta > 0 ? (away > 0.25 ? 1 : 0) : away < 0.75 ? 0 : 1;
}
