import { appearance } from "./appearance.svelte";
import type { ArtistRef } from "./refs";

/// Opening an artist from the Artists page's panel: the panel grows into the artist
/// page's header (ArtistHero) instead of the page swapping under it. The two draw the
/// same things (the portrait, the name, Play and Shuffle on the artist's own colours), so
/// each travels from its place in the panel to its place in the header, marked in both by
/// `data-open-part`.
///
/// The route changes at once, as everywhere. A copy of the panel stays where it was until
/// the header is up (a Local page needs a moment to read the library, TIDAL's a request),
/// then the header takes over from the panel's box and the copy dissolves.

export type ArtistTint = { primary: string; secondary: string; tertiary: string };

/// Now Playing's cover morph curve.
const EASE = "cubic-bezier(0.2, 0, 0, 1)";
const OPEN_MS = 440;
const GHOST_FADE_MS = 200;
/// The copy's albums and tracks go sooner, before the header's name grows over them.
const CONTENT_FADE_MS = 130;
/// What the panel does not have (fans, the bio, the heart, the shelves) follows.
const LATE_DELAY_MS = 170;
const LATE_MS = 240;
/// A page that is not up by then arrives on its own.
const WAIT_MS = 700;

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface ArtistOpening {
  artist: ArtistRef;
  tint: ArtistTint | null;
  panel: Box;
  parts: Map<string, { box: Box; fontSize: number }>;
  ghost: HTMLElement;
}

let pending: { opening: ArtistOpening; timer: ReturnType<typeof setTimeout> } | null = null;

const boxOf = (node: Element): Box => {
  const { left, top, width, height } = node.getBoundingClientRect();
  return { left, top, width, height };
};

const partsOf = (node: Element) =>
  new Map([...node.querySelectorAll<HTMLElement>("[data-open-part]")].map((part) => [part.dataset.openPart ?? "", part]));

/// Fades the copy of the panel out and removes it.
function dissolve(ghost: HTMLElement, duration = GHOST_FADE_MS) {
  if (!ghost.isConnected) return;
  const fade = ghost.animate([{ opacity: 1 }, { opacity: 0 }], {
    duration,
    easing: "ease-out",
    fill: "forwards",
  });
  const remove = () => ghost.remove();
  fade.finished.then(remove, remove);
}

/// Call right before navigating to `artist`'s page: remembers where the panel and its
/// parts are, and leaves a copy of it over the page. Nothing happens with reduced motion,
/// or while the panel is not shown (a narrow page).
export function beginArtistOpen(artist: ArtistRef, panel: HTMLElement | null, tint: ArtistTint | null) {
  cancelArtistOpen();
  if (!panel || appearance.reducedMotion) return;
  const box = boxOf(panel);
  if (box.width === 0 || box.height === 0) return;
  const parts: ArtistOpening["parts"] = new Map();
  for (const [name, part] of partsOf(panel)) {
    parts.set(name, { box: boxOf(part), fontSize: Number.parseFloat(getComputedStyle(part).fontSize) || 0 });
  }
  const ghost = panel.cloneNode(true) as HTMLElement;
  ghost.inert = true;
  ghost.setAttribute("aria-hidden", "true");
  Object.assign(ghost.style, {
    position: "fixed",
    left: `${box.left}px`,
    top: `${box.top}px`,
    width: `${box.width}px`,
    height: `${box.height}px`,
    margin: "0",
    zIndex: "3",
    pointerEvents: "none",
  });
  // In the scroller, so the modes' own rules for the page still reach it.
  (panel.closest("#main") ?? document.body).append(ghost);
  const opening = { artist, tint, panel: box, parts, ghost };
  pending = { opening, timer: setTimeout(cancelArtistOpen, WAIT_MS) };
}

/// Drops an opening no header has taken (the page was slow, failed, or was left).
export function cancelArtistOpen() {
  if (!pending) return;
  clearTimeout(pending.timer);
  const { ghost } = pending.opening;
  pending = null;
  dissolve(ghost);
}

/// The header of `artist`'s page takes the opening that led to it, once; null on any
/// other visit.
export function takeArtistOpen(artist: ArtistRef | undefined): ArtistOpening | null {
  if (!pending || pending.opening.artist !== artist) return null;
  clearTimeout(pending.timer);
  const { opening } = pending;
  pending = null;
  return opening;
}

/// Grows `hero` out of the panel's box. Only transforms, opacity and the header's clip
/// animate, so nothing is laid out again on the way.
export function playArtistOpen(opening: ArtistOpening, hero: HTMLElement) {
  const { ghost, panel } = opening;
  const box = boxOf(hero);
  if (box.width === 0) {
    dissolve(ghost);
    return;
  }
  // The page's own entrance would fade the header in from nothing.
  for (const animation of hero.closest(".page")?.getAnimations?.() ?? []) {
    if ((animation as CSSAnimation).animationName !== undefined) animation.finish();
  }
  const timing: KeyframeAnimationOptions = { duration: OPEN_MS, easing: EASE };
  const dy = panel.top - box.top;
  // Every box at rest is read first: once the header moves, its parts' boxes move with it.
  const targets = [...partsOf(hero)].map(([name, node]) => ({
    name,
    node,
    to: boxOf(node),
    fontSize: Number.parseFloat(getComputedStyle(node).fontSize) || 0,
  }));

  // The header, clipped to the panel's box and moved to its height. Over the shelves
  // below, which are already in place.
  const radius = getComputedStyle(hero).borderRadius || "0px";
  const right = Math.max(0, box.left + box.width - (panel.left + panel.width));
  const bottom = Math.max(0, box.height - panel.height);
  hero.style.zIndex = "2";
  const grow = hero.animate(
    [
      {
        transform: `translateY(${dy}px)`,
        clipPath: `inset(0 ${right}px ${bottom}px ${Math.max(0, panel.left - box.left)}px round ${radius})`,
      },
      { transform: "none", clipPath: `inset(0 0 0 0 round ${radius})` },
    ],
    timing,
  );
  const settle = () => hero.style.removeProperty("z-index");
  grow.finished.then(settle, settle);

  // Each shared part from its place in the panel. The header already carries it `dy`
  // down, on the same curve, so that is taken off.
  for (const { name, node, to, fontSize } of targets) {
    const from = opening.parts.get(name);
    if (!from || to.width === 0 || to.height === 0) continue;
    // Text by its size (a name's box is as wide as its line), anything else by its box.
    const scale =
      name === "name" && from.fontSize > 0 && fontSize > 0 ? from.fontSize / fontSize : from.box.height / to.height;
    const x = from.box.left - to.left;
    const y = from.box.top - to.top - dy;
    node.animate(
      [
        { transformOrigin: "0 0", transform: `translate(${x}px, ${y}px) scale(${scale})` },
        { transformOrigin: "0 0", transform: "none" },
      ],
      timing,
    );
  }

  const late = [...hero.querySelectorAll<HTMLElement>("[data-open-late]")];
  for (let next = hero.nextElementSibling; next; next = next.nextElementSibling) late.push(next as HTMLElement);
  for (const node of late) {
    node.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: LATE_MS,
      delay: LATE_DELAY_MS,
      easing: "ease-out",
      fill: "backwards",
    });
  }

  // The copy goes in two layers, both on the way up with the header: its ground behind
  // (a tall panel reaches below the header), and in front its albums and tracks alone.
  // In one piece its ground would cover the header's own portrait and name, which would
  // blink out and back.
  const ground = ghost.cloneNode(true) as HTMLElement;
  ground.style.zIndex = "1";
  ground.querySelector<HTMLElement>("[data-open-body]")?.style.setProperty("visibility", "hidden");
  ghost.before(ground);
  for (const layer of ghost.querySelectorAll<HTMLElement>("[data-open-ground]")) layer.style.display = "none";
  ghost.style.background = "none";
  ghost.style.borderColor = "transparent";
  for (const part of partsOf(ghost).values()) part.style.visibility = "hidden";
  for (const layer of [ground, ghost]) {
    layer.animate([{ transform: "none" }, { transform: `translateY(${-dy}px)` }], timing);
  }
  dissolve(ground);
  dissolve(ghost, CONTENT_FADE_MS);
}
