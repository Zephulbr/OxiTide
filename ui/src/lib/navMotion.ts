/// The sidebar's motion (spec 2026-12-09 sidebar sources, "Motion"; DESIGN §2.17): opening a
/// source glides the names that stay, leaves a fading copy of the pages that left, and fades
/// the new pages in where they will stay; the Switcher's plate slides; the current page's pill
/// glides within a group. Transform and opacity only, never height. The callers gate it on
/// `appearance.navMotion` (Atmosphere without reduced motion); without it everything changes
/// at once, but an opened source's name still keeps its place on screen.

export const EASE_IN_OUT = "cubic-bezier(0.4, 0, 0.2, 1)";
export const EASE_OUT = "cubic-bezier(0.215, 0.61, 0.355, 1)";
export const EASE_EXIT = "cubic-bezier(0.5, 0, 0.75, 0)";

/// Names glide for 180 ms, plus up to 140 ms for a long way (a quarter of a ms per pixel).
export function glideMs(distance: number): number {
  return 180 + Math.min(140, Math.abs(distance) / 4);
}

/// Pages leaving fade out over 110 ms (`--ease-exit`), the queue's leave.
const LEAVE_MS = 110;
/// Pages arriving fade in over 180 ms, once the names are 55% through their glide (40 ms when
/// nothing moves).
const ARRIVE_MS = 180;
const ARRIVE_WAIT_MS = 40;
const ARRIVE_AT = 0.55;
/// The pill between groups: out in one, in at the other.
const PILL_SWAP_MS = 130;
const PILL_GLIDE_MS = 180;
/// The Switcher's plate (`--dur-view`).
const PLATE_MS = 240;

type Animatable = Element & { animate: Element["animate"] };

function animates(element: Element | null | undefined): element is Animatable {
  return !!element && typeof (element as Partial<Animatable>).animate === "function";
}

/// A copy of what left, taken before it goes: shown where it was, in the overlay above the
/// scroller (so it never adds to the scroll height), while it fades.
export interface Ghost {
  node: HTMLElement;
  rect: DOMRect;
}

export function takeGhost(element: Element, clip: DOMRect | null): Ghost | null {
  const rect = element.getBoundingClientRect();
  // Out of sight: nothing to fade.
  if (clip && (rect.bottom <= clip.top || rect.top >= clip.bottom)) return null;
  const node = element.cloneNode(true) as HTMLElement;
  node.removeAttribute("id");
  for (const named of node.querySelectorAll("[id]")) named.removeAttribute("id");
  node.setAttribute("aria-hidden", "true");
  node.inert = true;
  return { node, rect };
}

/// Lays the overlay over the scroller's box and fades each ghost out where it was seen.
export function fadeGhosts(ghosts: readonly Ghost[], layer: HTMLElement, over: HTMLElement, ms = LEAVE_MS): Animation[] {
  if (ghosts.length === 0) return [];
  const area = over.getBoundingClientRect();
  const host = layer.offsetParent?.getBoundingClientRect() ?? { left: 0, top: 0 };
  Object.assign(layer.style, {
    left: `${area.left - host.left}px`,
    top: `${area.top - host.top}px`,
    width: `${area.width}px`,
    height: `${area.height}px`,
  });
  const played: Animation[] = [];
  for (const { node, rect } of ghosts) {
    Object.assign(node.style, {
      position: "absolute",
      margin: "0",
      left: `${rect.left - area.left}px`,
      top: `${rect.top - area.top}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
      pointerEvents: "none",
    });
    layer.appendChild(node);
    // Without Web Animations (jsdom) there is nothing to fade.
    if (typeof (node as { animate?: unknown }).animate !== "function") {
      node.remove();
      continue;
    }
    const fade = node.animate([{ opacity: 1 }, { opacity: 0 }], { duration: ms, easing: EASE_EXIT, fill: "forwards" });
    fade.onfinish = fade.oncancel = () => node.remove();
    played.push(fade);
  }
  return played;
}

// ---- Opening a source: the names glide, the old pages fade, the new ones fade in ----

export interface GlideSnapshot {
  scroll: number;
  /// Each keyed element's top on screen, as seen (mid-glide included).
  tops: Map<string, number>;
  ghosts: Ghost[];
}

export interface GlideParts {
  scroller: HTMLElement;
  /// The elements that stay and may move, by key (each source's block, moved as a unit).
  items: Map<string, HTMLElement>;
}

export interface NavGlide {
  /// Before the change reaches the DOM: where everything is, and copies of what will leave.
  capture(parts: GlideParts, leaving: readonly Element[]): GlideSnapshot;
  /// After it: keeps `anchor` where it was on screen when the list can scroll that far, then
  /// (with motion) glides what moved, fades the ghosts in `layer`, and fades `entering` in.
  play(
    snap: GlideSnapshot,
    parts: GlideParts & { anchor: string | null; layer: HTMLElement | null; entering: readonly Element[]; motion: boolean },
  ): void;
}

export function createNavGlide(): NavGlide {
  let running: Animation[] = [];

  function stop() {
    for (const animation of running) animation.cancel();
    running = [];
  }

  return {
    capture({ scroller, items }, leaving) {
      const tops = new Map<string, number>();
      for (const [key, element] of items) tops.set(key, element.getBoundingClientRect().top);
      const clip = scroller.getBoundingClientRect();
      const ghosts = leaving.map((element) => takeGhost(element, clip)).filter((ghost) => ghost !== null);
      // From here the new layout is measured without the old glide's transforms.
      stop();
      return { scroll: scroller.scrollTop, tops, ghosts };
    },

    play(snap, { scroller, items, anchor, layer, entering, motion }) {
      // Measured at the scroll position the new layout landed on (the browser may already have
      // clamped it to a shorter list).
      const landed = scroller.scrollTop;
      const at = new Map<string, number>();
      for (const [key, element] of items) at.set(key, element.getBoundingClientRect().top);
      // The opened name keeps its place on screen, as far as the list can scroll.
      const before = anchor === null ? undefined : snap.tops.get(anchor);
      const after = anchor === null ? undefined : at.get(anchor);
      if (before !== undefined && after !== undefined && Math.abs(after - before) > 0.5) {
        scroller.scrollTop = landed + (after - before);
      }
      const held = scroller.scrollTop - landed;
      const scrolled = scroller.scrollTop - snap.scroll;
      if (!motion) return;

      // When the scroll position changed (the list got shorter, or the name was held), the
      // whole content glides by it, so what stays in place starts where it was seen; each
      // moved element adds its own move on top.
      const moves: [HTMLElement, number][] = [];
      let far = Math.abs(scrolled);
      for (const [key, element] of items) {
        const from = snap.tops.get(key);
        const measured = at.get(key);
        if (from === undefined || measured === undefined) continue;
        const to = measured - held;
        far = Math.max(far, Math.abs(from - to));
        const offset = from - to - scrolled;
        if (Math.abs(offset) > 0.5) moves.push([element, offset]);
      }
      const ms = glideMs(far);
      const glide = { duration: ms, easing: EASE_IN_OUT };
      if (Math.abs(scrolled) > 0.5) {
        for (const child of scroller.children) {
          if (!animates(child)) continue;
          running.push(child.animate([{ transform: `translateY(${scrolled}px)` }, { transform: "none" }], glide));
        }
      }
      for (const [element, offset] of moves) {
        if (!animates(element)) continue;
        running.push(element.animate([{ transform: `translateY(${offset}px)` }, { transform: "none" }], glide));
      }
      if (layer) running.push(...fadeGhosts(snap.ghosts, layer, scroller));
      const wait = moves.length > 0 || Math.abs(scrolled) > 0.5 ? ms * ARRIVE_AT : ARRIVE_WAIT_MS;
      for (const element of entering) {
        if (!animates(element)) continue;
        running.push(
          element.animate([{ opacity: 0 }, { opacity: 1 }], { duration: ARRIVE_MS, delay: wait, easing: EASE_OUT, fill: "backwards" }),
        );
      }
    },
  };
}

// ---- The Switcher's plate: it slides from the old key to the new one ----

/// The plate's place in its track before a change; null when there was none.
export function plateAt(track: HTMLElement | null): DOMRect | null {
  const plate = track?.querySelector<HTMLElement>("[data-plate]");
  return plate ? plate.getBoundingClientRect() : null;
}

/// Slides the (new) plate from where the old one was: transform only. Keys of equal size only
/// move; a plate between options of different widths (the choice control) also scales from the
/// old size, from its top-left corner.
export function slidePlate(track: HTMLElement | null, from: DOMRect | null, motion: boolean): Animation | null {
  const plate = track?.querySelector<HTMLElement>("[data-plate]");
  if (!motion || !from || !plate || !animates(plate)) return null;
  const to = plate.getBoundingClientRect();
  const dx = from.left - to.left;
  const dy = from.top - to.top;
  if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return null;
  const sx = to.width > 0 ? from.width / to.width : 1;
  const sy = to.height > 0 ? from.height / to.height : 1;
  const scale = Math.abs(sx - 1) > 0.005 || Math.abs(sy - 1) > 0.005 ? ` scale(${sx}, ${sy})` : "";
  return plate.animate(
    [
      { transform: `translate(${dx}px, ${dy}px)${scale}`, transformOrigin: "0 0" },
      { transform: "none", transformOrigin: "0 0" },
    ],
    { duration: PLATE_MS, easing: EASE_IN_OUT },
  );
}

// ---- The current page's pill: it glides within a group, swaps between groups ----

export interface PillSnapshot {
  group: Element | null;
  /// The pill's top within its group.
  offset: number;
  ghost: Ghost | null;
}

function pillIn(root: ParentNode): HTMLElement | null {
  return root.querySelector<HTMLElement>("[data-pill]");
}

export function capturePill(root: HTMLElement | null): PillSnapshot | null {
  const pill = root ? pillIn(root) : null;
  if (!pill) return null;
  const group = pill.closest("[data-pill-group]");
  const top = pill.getBoundingClientRect().top;
  return {
    group,
    offset: top - (group?.getBoundingClientRect().top ?? 0),
    ghost: takeGhost(pill, null),
  };
}

export function playPill(
  root: HTMLElement | null,
  snap: PillSnapshot | null,
  { layer, over, motion }: { layer: HTMLElement | null; over: HTMLElement | null; motion: boolean },
) {
  if (!motion || !root) return;
  const pill = pillIn(root);
  if (pill && snap?.group && pill.closest("[data-pill-group]") === snap.group && snap.group.isConnected) {
    const offset = pill.getBoundingClientRect().top - snap.group.getBoundingClientRect().top;
    const dy = snap.offset - offset;
    if (Math.abs(dy) > 0.5 && animates(pill)) {
      pill.animate([{ transform: `translateY(${dy}px)` }, { transform: "none" }], {
        duration: PILL_GLIDE_MS,
        easing: EASE_IN_OUT,
      });
    }
    return;
  }
  if (snap?.ghost && layer && over) fadeGhosts([snap.ghost], layer, over, PILL_SWAP_MS);
  if (pill && animates(pill)) {
    pill.animate([{ opacity: 0 }, { opacity: 1 }], { duration: PILL_SWAP_MS, easing: EASE_OUT });
  }
}
