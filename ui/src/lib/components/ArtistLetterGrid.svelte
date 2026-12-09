<script lang="ts" generics="T">
  import type { Snippet } from "svelte";
  import { t } from "../i18n.svelte";

  /// An artists grid in name order (UP plan T6), shared by TIDAL's Artists page and
  /// Local's. One flowing grid: each letter's first artist has its letter drawn behind
  /// it as a large outline, instead of a full-width divider row per letter, so a library
  /// with a few artists per letter never reads as mostly empty rows. A rail down the
  /// right side lists the letters present (only those), marks the one in view and jumps
  /// to each; under the pointer it magnifies like a dock. `lead` is a card before the
  /// first letter (the own profile).
  let {
    groups,
    key,
    cell,
    lead,
    arrive = false,
  }: {
    groups: readonly { letter: string; artists: readonly T[] }[];
    key: (item: T) => string | number;
    cell: Snippet<[T]>;
    lead?: Snippet;
    arrive?: boolean;
  } = $props();

  let grid = $state<HTMLElement | undefined>();
  let rail = $state<HTMLElement | undefined>();
  /// The letter whose artists are in view (the rail's marker).
  let current = $state<string | null>(null);
  /// The letter just jumped to: its outline flares once.
  let flared = $state<string | null>(null);
  /// The letter last jumped to, holding the marker while its first artist shows.
  let jumped: string | null = null;
  /// The rail's magnification per letter while the pointer is over it (1 = rest).
  let scales = $state<Record<string, number>>({});

  const reduced = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;

  /// Scrolls to a letter's first artist and focuses it, so the keyboard lands there too.
  function jump(letter: string) {
    const target = grid?.querySelector<HTMLElement>(`[data-letter="${CSS.escape(letter)}"]`);
    if (!target) return;
    target.scrollIntoView({ block: "center", behavior: reduced() ? "auto" : "smooth" });
    target.querySelector<HTMLElement>("button")?.focus({ preventScroll: true });
    current = letter;
    jumped = letter;
    flared = null;
    // A new frame, so jumping to the same letter again replays the flare.
    requestAnimationFrame(() => (flared = letter));
  }

  /// The element that scrolls the page (`.main`), else the window.
  function scroller(node: HTMLElement): HTMLElement | null {
    for (let el = node.parentElement; el; el = el.parentElement) {
      const overflow = getComputedStyle(el).overflowY;
      if (overflow === "auto" || overflow === "scroll") return el;
    }
    return null;
  }

  // The letter in view: the letter of the first artist still showing at the top of the
  // scroller, so a page that opens at the top reads A. A letter just jumped to holds
  // the marker while its first artist is on screen (the last letters can never reach
  // the top). Read on scroll, once per frame.
  $effect(() => {
    const node = grid;
    if (!node || groups.length < 2) return;
    const scroll = scroller(node);
    const target: HTMLElement | Window = scroll ?? window;
    let frame = 0;
    const read = () => {
      frame = 0;
      const top = scroll ? scroll.getBoundingClientRect().top : 0;
      const bottom = top + (scroll ? scroll.clientHeight : window.innerHeight);
      if (jumped !== null) {
        const first = node.querySelector<HTMLElement>(`[data-letter="${CSS.escape(jumped)}"]`);
        const box = first?.getBoundingClientRect();
        if (box && box.bottom > top && box.top < bottom) {
          current = jumped;
          return;
        }
        jumped = null;
      }
      let found: string | null = null;
      for (const item of node.querySelectorAll<HTMLElement>("[data-group]")) {
        if (item.getBoundingClientRect().bottom > top + 24) {
          found = item.dataset.group ?? null;
          break;
        }
      }
      current = found ?? groups[0]?.letter ?? null;
    };
    const onScroll = () => {
      if (frame === 0) frame = requestAnimationFrame(read);
    };
    // Scrolling by hand lets go of a jump.
    const release = () => {
      jumped = null;
      onScroll();
    };
    read();
    target.addEventListener("scroll", onScroll, { passive: true });
    target.addEventListener("wheel", release, { passive: true });
    target.addEventListener("touchstart", release, { passive: true });
    window.addEventListener("resize", onScroll);
    return () => {
      if (frame !== 0) cancelAnimationFrame(frame);
      target.removeEventListener("scroll", onScroll);
      target.removeEventListener("wheel", release);
      target.removeEventListener("touchstart", release);
      window.removeEventListener("resize", onScroll);
    };
  });

  /// The dock: each letter grows with the pointer's nearness (up to 1.7×, within about
  /// three letters), and leans out to the left as it grows.
  function magnify(event: PointerEvent) {
    if (event.pointerType === "touch" || reduced() || !rail) return;
    const next: Record<string, number> = {};
    for (const button of rail.querySelectorAll<HTMLElement>("button[data-key]")) {
      const box = button.getBoundingClientRect();
      const distance = Math.abs(event.clientY - (box.top + box.height / 2));
      const near = Math.max(0, 1 - distance / 56);
      next[button.dataset.key!] = 1 + 0.7 * near * near;
    }
    scales = next;
  }

  /// The marker's place: the current letter's slot, as a fraction of the rail.
  const markerIndex = $derived(Math.max(0, groups.findIndex((group) => group.letter === current)));
</script>

<div class="letter-grid" class:has-rail={groups.length > 1}>
  <div class="grid pane" class:arrive role="list" bind:this={grid}>
    {#if lead}<div class="cell" role="listitem">{@render lead()}</div>{/if}
    {#each groups as group (group.letter)}
      {#each group.artists as item, i (key(item))}
        <div
          class="cell"
          class:first={i === 0}
          role="listitem"
          data-group={group.letter}
          data-letter={i === 0 ? group.letter : undefined}
        >
          {#if i === 0}<span class="letter-outline" class:flare={flared === group.letter} aria-hidden="true"
              onanimationend={() => (flared = null)}>{group.letter}</span>{/if}
          {@render cell(item)}
        </div>
      {/each}
    {/each}
  </div>
  {#if groups.length > 1}
    <nav
      class="rail"
      class:arrive
      class:magnified={Object.keys(scales).length > 0}
      aria-label={t("artists.jumpTo")}
      bind:this={rail}
      onpointermove={magnify}
      onpointerleave={() => (scales = {})}
      style:--marker={markerIndex}
    >
      <span class="marker" aria-hidden="true"></span>
      {#each groups as group (group.letter)}
        <button
          type="button"
          class="letter"
          class:current={current === group.letter}
          aria-current={current === group.letter ? "location" : undefined}
          data-key={group.letter}
          style:--scale={scales[group.letter] ?? 1}
          onclick={() => jump(group.letter)}
        ><span class="glyph">{group.letter}</span></button>
      {/each}
    </nav>
  {/if}
</div>

<style>
  /* The grid, and the rail beside it on the right. */
  .letter-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-items: start;
  }
  .letter-grid.has-rail {
    grid-template-columns: minmax(0, 1fr) auto;
    column-gap: 18px;
  }
  /* The rail stays beside the artists as the page scrolls. Every letter has one slot
     (22px), the same size at rest; only letters with artists are listed. */
  .rail {
    --slot: 22px;
    position: sticky;
    top: 16px;
    margin-top: 26px;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    width: 28px;
    max-height: calc(100dvh - var(--player-height) - 96px);
    overflow: visible;
  }
  /* The letter in view sits on an accent pill that glides between slots. */
  .marker {
    position: absolute;
    top: 0;
    right: 0;
    width: 28px;
    height: var(--slot);
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    transform: translateY(calc(var(--marker) * var(--slot)));
    transition:
      transform var(--dur-view) var(--ease-in-out),
      opacity var(--dur-state) var(--ease-enter);
    pointer-events: none;
  }
  .magnified .marker {
    opacity: 0;
  }
  .letter {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex: 0 0 var(--slot);
    height: var(--slot);
    padding: 0 9px 0 0;
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 700;
    line-height: 1;
  }
  .letter:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  /* The dock: the glyph grows from its right edge and leans out to the left, so the
     grown letters never cover each other's slots. The pointer's moves ease in. */
  .glyph {
    display: inline-block;
    min-width: 10px;
    text-align: center;
    transform-origin: right center;
    transform: translateX(calc((1 - var(--scale)) * 14px)) scale(var(--scale));
    transition:
      transform 140ms var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  .magnified .glyph {
    transition-duration: 90ms, var(--dur-state);
  }
  .letter:hover,
  .letter.current {
    color: var(--accent);
  }
  .letter:hover .glyph {
    color: var(--text);
  }
  @media (prefers-reduced-motion: reduce) {
    .marker,
    .glyph {
      transition: none;
    }
  }
  /* Albums' columns: eight across a wide window, stepping down as the page narrows
     (the page is the size container; a query, not a JS count). */
  /* The rows sit further apart than Albums' so each outline rises into clear space;
     the first row is held down from the header by as much. */
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 8), minmax(0, 1fr));
    gap: 30px 14px;
    padding-top: 26px;
  }
  @container (max-width: 1240px) {
    .grid { --cols: 7; }
  }
  @container (max-width: 1080px) {
    .grid { --cols: 6; }
  }
  @container (max-width: 920px) {
    .grid { --cols: 5; }
  }
  @container (max-width: 760px) {
    .grid { --cols: 4; }
  }
  @container (max-width: 600px) {
    .grid { --cols: 3; }
  }
  @container (max-width: 440px) {
    .grid { --cols: 2; }
  }
  .cell {
    position: relative;
    min-width: 0;
    scroll-margin-block: 80px;
  }
  /* A letter's first artist sizes its outline (cqi: the cell's width). */
  .cell.first {
    container-type: inline-size;
  }
  /* The card stands in front of its letter. */
  .cell.first > :global(*:not(.letter-outline)) {
    position: relative;
    z-index: 1;
  }
  /* A letter's first artist: its letter, outlined and larger than the portrait,
     rises behind it from the top left, so the outline frames the circle. The stroke
     is the accent, faint; hovering the artist brings it up, and the letter jumped to
     flares once. */
  .letter-outline {
    position: absolute;
    z-index: 0;
    left: -18cqi;
    top: -30cqi;
    font-family: var(--font-display);
    font-size: 118cqi;
    font-weight: 800;
    line-height: 1;
    letter-spacing: -0.06em;
    color: transparent;
    -webkit-text-stroke: 1.5px color-mix(in srgb, var(--accent) 50%, transparent);
    pointer-events: none;
    user-select: none;
    transition:
      -webkit-text-stroke-color var(--dur-state) var(--ease-enter),
      transform var(--dur-view) var(--ease-enter);
  }
  .cell.first:hover .letter-outline,
  .cell.first:focus-within .letter-outline {
    -webkit-text-stroke-color: color-mix(in srgb, var(--accent) 85%, transparent);
    transform: translate(-3cqi, -3cqi);
  }
  .letter-outline.flare {
    animation: letter-flare 900ms var(--ease-in-out);
  }
  @keyframes letter-flare {
    30% {
      -webkit-text-stroke-color: var(--accent);
      transform: translate(-4cqi, -4cqi) scale(1.04);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .letter-outline {
      transition: none;
    }
    .cell.first:hover .letter-outline,
    .cell.first:focus-within .letter-outline {
      transform: none;
    }
    .letter-outline.flare {
      animation: none;
    }
  }
</style>
