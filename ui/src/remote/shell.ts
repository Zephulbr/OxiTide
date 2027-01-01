import type { Spot } from "./dock";
import { BOTTOM_TRAVEL, bottomAfterScroll, bottomSettles } from "./gestures";
import { motion } from "./motion";

/// The numbers that move the shell (plan P-2), each 0 to 1, except the tab's (0 to 2). They follow a finger or a
/// short animation, and whoever draws reads them. Nothing here is Svelte state: a move of the finger must not
/// run a component.

export type Ease = (u: number) => number;

/// `cubic-bezier(x1, y1, x2, y2)` as a function.
export function bezier(x1: number, y1: number, x2: number, y2: number): Ease {
  const at = (a: number, b: number, u: number) => 3 * (1 - u) ** 2 * u * a + 3 * (1 - u) * u * u * b + u ** 3;
  const slope = (a: number, b: number, u: number) =>
    3 * (1 - u) ** 2 * a + 6 * (1 - u) * u * (b - a) + 3 * u * u * (1 - b);
  return (x) => {
    let u = x;
    for (let i = 0; i < 7; i += 1) {
      const d = slope(x1, x2, u);
      if (Math.abs(d) < 1e-5) break;
      u -= (at(x1, x2, u) - x) / d;
    }
    return at(y1, y2, Math.min(1, Math.max(0, u)));
  };
}

/// Opening and closing by a tap.
export const GLIDE = bezier(0.2, 0, 0, 1);
/// After a finger: it is already moving.
export const OUT = bezier(0.2, 0.7, 0.3, 1);

export class Glide {
  private value: number;
  private frame = 0;
  private finish: (() => void) | null = null;
  /// Where it is going, or where it is.
  goal: number;

  constructor(
    at: number,
    private readonly paint: () => void,
  ) {
    this.value = at;
    this.goal = at;
  }

  get at(): number {
    return this.value;
  }

  get moving(): boolean {
    return this.frame !== 0;
  }

  /// With the finger, or at once.
  set(at: number) {
    this.stop();
    this.goal = at;
    this.write(at);
  }

  stop() {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.finish = null;
  }

  /// `done` is not called when something else takes over first.
  to(goal: number, ms: number, ease: Ease = OUT, done?: () => void) {
    this.stop();
    this.goal = goal;
    const from = this.value;
    const span = motion(ms);
    if (span <= 0 || from === goal) {
      this.write(goal);
      done?.();
      return;
    }
    this.finish = done ?? null;
    let start = 0;
    const step = (now: number) => {
      start ||= now;
      const u = Math.min(1, (now - start) / span);
      this.frame = u < 1 ? requestAnimationFrame(step) : 0;
      this.write(u < 1 ? from + (goal - from) * ease(u) : goal);
      if (u < 1) return;
      const finish = this.finish;
      this.finish = null;
      finish?.();
    };
    this.frame = requestAnimationFrame(step);
  }

  /// Follows a goal that moves itself, a little behind it, so that a scroll's jumps do not show.
  chase(goal: number) {
    if (motion(1) === 0) return this.set(goal);
    this.goal = goal;
    if (this.frame && !this.finish) return;
    this.stop();
    let last = 0;
    const step = (now: number) => {
      const dt = last ? Math.min(50, now - last) : 16;
      last = now;
      const left = this.goal - this.value;
      const there = Math.abs(left) < 0.003;
      this.frame = there ? 0 : requestAnimationFrame(step);
      this.write(there ? this.goal : this.value + left * (1 - Math.exp(-dt / 70)));
    };
    this.frame = requestAnimationFrame(step);
  }

  private write(at: number) {
    if (at === this.value) return;
    this.value = at;
    this.paint();
  }
}

/// How long the scrolling rests before the bottom settles.
const REST_MS = 140;

export class Shell {
  private readonly painters = new Set<() => void>();
  private readonly repaint = () => {
    for (const paint of this.painters) paint();
  };

  /// How far the player is open.
  readonly player = new Glide(0, this.repaint);
  /// How far the queue or the lyrics are up in it.
  readonly panel = new Glide(0, this.repaint);
  /// How far the bottom has made room.
  readonly away = new Glide(0, this.repaint);
  /// Where between the tabs the page is: 0 Home, 1 Explore, 2 Library.
  readonly tab = new Glide(0, this.repaint);
  /// How much of Explore's search bar is there, and of the bar with a page's own keys.
  readonly search = new Glide(0, this.repaint);
  readonly keys = new Glide(0, this.repaint);
  /// The cover is a record (0) or a sleeve (1).
  readonly square = new Glide(0, this.repaint);
  /// How far (px) the player's cover is off its place, sideways.
  readonly slid = new Glide(0, this.repaint);
  /// How far (px) a finger pulls the cover that stays, sideways.
  readonly pulled = new Glide(0, this.repaint);
  /// How well the sign on it shows, which says what that pull is about to do.
  readonly sign = new Glide(0, this.repaint);
  /// Which way it points, and whether letting go now does it.
  signs = { back: false, sure: false };

  /// The screen the bottom lies on. `base` is where its lowest edge is, from the top.
  room = { width: 0, height: 0, base: 0 };
  /// Where the player has its big cover, and the small one over the queue.
  deck: Spot = { x: 0, y: 0, size: 0 };
  parked: Spot = { x: 0, y: 0, size: 0 };
  /// How far up the keys under the queue and the lyrics go (px, over the screen's safe edge).
  low = 64;
  /// Nothing plays, so there is no cover that could stay: the tabs stay instead.
  empty = true;
  /// A text box has the keyboard.
  typing = false;

  private touching = false;
  private seen = 0;
  /// How far the page could be scrolled then.
  private end = 0;
  /// Where the finger's scrolling has it; `away` follows a little behind.
  private pushed = 0;
  private lastDelta = 0;
  private resting: ReturnType<typeof setTimeout> | null = null;

  /// Calls `paint` now and whenever a number changes. Returns the stop.
  watch(paint: () => void): () => void {
    this.painters.add(paint);
    paint();
    return () => void this.painters.delete(paint);
  }

  resize(room: { width: number; height: number; base: number }) {
    this.room = room;
    this.repaint();
  }

  /// The player has measured where its covers go.
  place(deck: Spot, parked: Spot) {
    this.deck = deck;
    this.parked = parked;
    this.repaint();
  }

  /// The player or the queue in it is on its way, or a record is turning into a sleeve.
  get between(): boolean {
    return [this.player.at, this.panel.at, this.square.at].some((at) => at > 0 && at < 1);
  }

  /// Only the cover is left at the bottom.
  get lone(): boolean {
    return this.away.at > 0.7;
  }

  /// The page scrolled to `y`, of `room` in all.
  scrolled(y: number, room: number) {
    // Past an end and back (Safari's bounce) is no scrolling.
    const end = Math.max(0, room);
    const at = Math.min(end, Math.max(0, y));
    const from = this.seen;
    // Nor is an end that came up to where the page was, because the address bar went or a list got shorter.
    const met = end < this.end && at === end && at < from;
    this.seen = at;
    this.end = end;
    if (at === from || this.typing || this.empty || this.player.goal > 0) return;
    if (!met) this.lastDelta = at - from;
    this.hide(bottomAfterScroll(this.pushed, met ? 0 : at - from, at, end));
    this.settleSoon();
  }

  /// Another page is there, at `y`. That is no scrolling, and it starts with all of the bottom.
  arrived(y: number) {
    this.seen = y;
    this.end = 0;
    if (!this.typing) this.hide(0);
  }

  touch(down: boolean) {
    this.touching = down;
    if (!down) this.settleSoon();
  }

  /// Puts the bottom away (1) or brings it back (0).
  hide(to: number) {
    if (this.resting) clearTimeout(this.resting);
    this.resting = null;
    // Without a cover to stay the tabs do, unless the keyboard needs their place.
    const goal = this.empty && !this.typing ? 0 : to;
    this.pushed = goal;
    this.away.chase(motion(1) === 0 ? Math.round(goal) : goal);
  }

  /// The cover that stays is pulled down by `dy`.
  pull(dy: number) {
    this.pushed = Math.min(1, Math.max(0, 1 - dy / BOTTOM_TRAVEL));
    this.away.set(this.pushed);
  }

  private settleSoon() {
    if (this.resting) clearTimeout(this.resting);
    this.resting = setTimeout(() => {
      this.resting = null;
      if (!this.touching && this.pushed > 0 && this.pushed < 1) this.hide(bottomSettles(this.pushed, this.lastDelta));
    }, REST_MS);
  }
}
