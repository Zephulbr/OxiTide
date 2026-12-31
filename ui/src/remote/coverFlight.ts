import { motion } from "./motion";

/// The cover that was tapped becomes the page's own, and goes back to its place on Back (RM2-D9). What the link
/// shows is also what its page shows until the PC has answered.

export interface Seed {
  title: string;
  image: string;
}

/// A link that was tapped, as it was then.
export interface Tapped {
  link: HTMLElement;
  href: string;
  art: HTMLElement | null;
  at: DOMRect | null;
  seed: Seed | null;
}

/// Reads the link under `target`. Ask before its page opens.
export function tapped(target: EventTarget | null): Tapped | null {
  const link = target instanceof Element ? target.closest<HTMLElement>("a[href]") : null;
  if (!link) return null;
  const art = link.querySelector<HTMLElement>(".art");
  const title = link.querySelector(".title")?.textContent?.trim() ?? "";
  const image = art?.querySelector("img")?.getAttribute("src") ?? "";
  return {
    link,
    href: link.getAttribute("href") ?? "",
    art,
    at: art?.getBoundingClientRect() ?? null,
    seed: art && title ? { title, image } : null,
  };
}

/// A page's cover as it was when the page went away.
interface Leaving {
  from: Tapped;
  cover: HTMLElement;
  at: DOMRect;
}

const GROW = { duration: 420, easing: "cubic-bezier(0.2, 0, 0, 1)" };
const SHRINK = { duration: 340, easing: "cubic-bezier(0.3, 0.1, 0.1, 1)" };
const RISE = { duration: 280, easing: "cubic-bezier(0.2, 0.7, 0.3, 1)" };

const onScreen = (at: DOMRect) => at.width > 0 && at.bottom > 0 && at.top < window.innerHeight && at.right > 0 && at.left < window.innerWidth;

const shift = (from: DOMRect, to: DOMRect) =>
  `translate(${(from.left - to.left).toFixed(1)}px, ${(from.top - to.top).toFixed(1)}px) scale(${(from.width / to.width).toFixed(4)})`;

export class Flights {
  private readonly opened = new Map<string, Tapped>();
  private flying: (() => void) | null = null;

  /// The page `key` was opened with this link.
  open(key: string, from: Tapped) {
    this.opened.set(key, from);
  }

  seed(key: string): Seed | null {
    return this.opened.get(key)?.seed ?? null;
  }

  link(key: string): HTMLElement | null {
    return this.opened.get(key)?.link ?? null;
  }

  /// Only the pages that are open are remembered.
  keep(keys: readonly string[]) {
    for (const key of this.opened.keys()) if (!keys.includes(key)) this.opened.delete(key);
  }

  /// A page has opened: its cover comes from the tapped one, and the rest of it rises a little.
  arrive(key: string, page: HTMLElement) {
    this.flying?.();
    if (motion(1) === 0 || !page.animate) return;
    const from = this.opened.get(key);
    const cover = page.querySelector<HTMLElement>("[data-cover]");
    const at = cover?.getBoundingClientRect();
    if (!cover || !from?.at || !at?.width || !onScreen(from.at)) return rise([page]);
    cover.animate(
      [
        { transform: shift(from.at, at), transformOrigin: "0 0" },
        { transform: "none", transformOrigin: "0 0" },
      ],
      GROW,
    );
    // Everything that does not hold the cover.
    const others: Element[] = [];
    for (let el: Element = cover; el !== page && el.parentElement; el = el.parentElement) {
      others.push(...[...el.parentElement.children].filter((beside) => beside !== el));
    }
    rise(others);
  }

  /// The page `key` is about to go away. Ask while it is still there.
  leave(key: string, page: HTMLElement | null): Leaving | null {
    const from = this.opened.get(key);
    const cover = page?.querySelector<HTMLElement>("[data-cover]");
    if (!from?.art || !cover || motion(1) === 0 || !cover.animate) return null;
    const at = cover.getBoundingClientRect();
    return onScreen(at) ? { from, cover: cover.cloneNode(true) as HTMLElement, at } : null;
  }

  /// It is gone, and `page` is there again, at its own place: the cover goes back to where it came from.
  back(page: HTMLElement, leaving: Leaving | null) {
    this.flying?.();
    if (motion(1) === 0 || !page.animate) return;
    page.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 220, easing: "ease-out" });
    if (!leaving) return;
    // A list that was made anew meanwhile has another link to the same page.
    const link = page.contains(leaving.from.link)
      ? leaving.from.art
      : page.querySelector<HTMLElement>(`a[href="${CSS.escape(leaving.from.href)}"] .art`);
    const at = link?.getBoundingClientRect();
    if (!link || !at || !onScreen(at)) return;
    const { cover } = leaving;
    const image = cover.querySelector("img");
    if (image) image.decoding = "sync";
    Object.assign(cover.style, {
      position: "fixed",
      zIndex: "6",
      margin: "0",
      left: `${at.left}px`,
      top: `${at.top}px`,
      width: `${at.width}px`,
      height: `${at.height}px`,
      pointerEvents: "none",
    });
    cover.setAttribute("aria-hidden", "true");
    page.parentElement?.append(cover);
    link.style.visibility = "hidden";
    const landed = () => {
      this.flying = null;
      link.style.visibility = "";
      cover.remove();
    };
    this.flying = landed;
    const flight = cover.animate(
      [
        { transform: shift(leaving.at, at), transformOrigin: "0 0" },
        { transform: "none", transformOrigin: "0 0" },
      ],
      SHRINK,
    );
    flight.onfinish = () => {
      if (this.flying === landed) landed();
    };
  }
}

function rise(elements: Element[]) {
  for (const el of elements) {
    el.animate([{ opacity: 0, translate: "0 14px" }, { opacity: 1, translate: "none" }], RISE);
  }
}
