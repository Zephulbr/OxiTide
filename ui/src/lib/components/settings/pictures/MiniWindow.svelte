<script module lang="ts">
  /// How long a part stays lit after its setting changed; then it fades.
  export const LIT_MS = 1400;
  /// "Expand panels on hover" acted out: the queue closes and a pointer appears, the pointer
  /// rests on the rail, then on the window's right edge. Afterwards the queue is back.
  export const HOVER_STEPS = [
    { at: "away", ms: 700 },
    { at: "side", ms: 1900 },
    { at: "queue", ms: 1900 },
  ] as const;
</script>

<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import type { InstrumentTone, PanelStyle } from "../../../api";

  /// OxiTide's window in miniature, from its real proportions (a 1280 x 800 window: the 248px
  /// sidebar, the 320px queue, the 80px player bar, the 12px float gap). It shows either the
  /// window as it is set now (Window layout) or another look (the Mode and Tone tiles): with
  /// `look`, the element carries that look's `data-*` attributes, so it draws with that look's
  /// real tokens (`data-sample`, tokens.css), and only the cover's colours come from the page.
  /// The part a setting changes turns to the accent colour for a moment, so it is easy to find
  /// (owner, 2026-12-21).
  let {
    look,
    bar = "docked",
    queue = null,
    hover = false,
    search = false,
    children,
  }: {
    look?: { mode: "atmosphere" | "instrument"; tone?: InstrumentTone; theme: "dark" | "light" };
    bar?: PanelStyle;
    /// The open queue's style; null draws it closed.
    queue?: PanelStyle | null;
    /// "Expand panels on hover": the sidebar is a rail. Turning it on acts it out once
    /// (`HOVER_STEPS`), and so does the pointer over the picture.
    hover?: boolean;
    /// The search field at the top right of Home.
    search?: boolean;
    /// Another page in place of Home; it has the window to itself, as Now Playing does.
    children?: Snippet;
  } = $props();

  type Part = "bar" | "queue" | "search";
  /// A new object for each change, so a second one starts the time again.
  let lit = $state.raw<{ part: Part } | null>(null);
  /// The step of `HOVER_STEPS` being shown, or -1.
  let step = $state(-1);
  const act = $derived(HOVER_STEPS[step]?.at);

  let before = untrack(() => ({ bar, queue, search, hover }));
  $effect.pre(() => {
    const now = { bar, queue, search, hover };
    untrack(() => {
      const part = (["bar", "queue", "search"] as const).find((key) => now[key] !== before[key]);
      if (part && !children) lit = { part };
      if (now.hover !== before.hover) step = now.hover ? 0 : -1;
      before = now;
    });
  });
  $effect(() => {
    if (!lit) return;
    const timer = setTimeout(() => (lit = null), LIT_MS);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    const now = HOVER_STEPS[step];
    if (!now) return;
    const timer = setTimeout(() => (step = step + 1 < HOVER_STEPS.length ? step + 1 : -1), now.ms);
    return () => clearTimeout(timer);
  });
</script>

<span
  class="window"
  class:bar-floats={bar === "floating"}
  class:queue-docks={queue === "docked"}
  class:queue-floats={queue === "floating"}
  class:hover
  class:search
  class:alone={children !== undefined}
  class:acting={act !== undefined}
  class:at-side={act === "side"}
  class:at-queue={act === "queue"}
  data-lit={lit?.part}
  data-sample={look ? "" : undefined}
  data-mode={look?.mode}
  data-tone={look?.tone}
  data-theme={look?.theme}
  style:--dyn-primary={look ? "inherit" : undefined}
  style:--dyn-on-primary={look ? "inherit" : undefined}
  style:--dyn-tertiary={look ? "inherit" : undefined}
  role="presentation"
  onpointerenter={() => {
    if (hover && step < 0) step = 0;
  }}
>
  <span class="wash"></span>
  {#if children}
    {@render children()}
  {:else}
    <span class="side lines"></span>
    <span class="page">
      <span class="field"></span>
      <span class="cards">{#each { length: 8 } as _, i (i)}<span></span>{/each}</span>
    </span>
    <span class="queue lines"></span>
  {/if}
  <span class="bar"></span>
  {#if !children}
    <span class="open lines"></span>
    <svg class="pointer" viewBox="0 0 24 24" width="15" height="15"><path d="M5 2l14 11-6.5.8L9 20z" /></svg>
  {/if}
</span>

<style>
  .window {
    --side: 19%;
    --rail: 5%;
    --queue: 25%;
    --bar: 10%;
    /* The float gap is 1.5% of the height; a little more, so it shows at this size. */
    --gap-x: 1.6%;
    --gap-y: 2.6%;
    --glide: var(--dur-view) var(--ease-in-out);
    /* The pointer's walk; what it opens waits for it. */
    --walk: 480ms;
    --tint: transparent;
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 10;
    overflow: hidden;
    contain: layout paint;
    border-radius: 6px;
    background: var(--bg);
    box-shadow: 0 0 0 1px var(--line);
    text-align: left;
  }
  .window span {
    display: block;
  }
  .window > span {
    position: absolute;
  }
  /* A sample keeps the page's cover colours and glides with none of its own. */
  .window[data-sample] {
    transition: none;
  }
  /* A dark look on a light page (the Tone tiles): the page's cover colours are tuned as dark ink
     on paper, so its covers would sink into the room. The same hues, lit for a dark one. */
  :global([data-theme="light"]) .window[data-theme="dark"] {
    --accent: oklch(from var(--dyn-primary) max(l, 0.74) c h);
    --quality-tier: oklch(from var(--dyn-tertiary) max(l, 0.7) c h);
  }
  /* The changed part: at once, then a slow fade (each part's `box-shadow` carries the tint). */
  .window[data-lit="bar"] .bar,
  .window[data-lit="queue"] .queue,
  .window[data-lit="search"] .field {
    --tint: color-mix(in srgb, var(--accent) 78%, transparent);
    --fade: var(--dur-micro);
  }
  /* The blurred cover behind the glass: only where the look has a backdrop. */
  .wash {
    inset: 0;
    opacity: var(--flag-backdrop-art);
    background:
      radial-gradient(70% 80% at 15% 10%, color-mix(in srgb, var(--accent) 42%, transparent), transparent),
      radial-gradient(70% 90% at 95% 60%, color-mix(in srgb, var(--quality-tier) 34%, transparent), transparent);
  }
  .side,
  .open {
    top: 0;
    bottom: var(--bar);
    left: 0;
    width: var(--side);
    border-right: 1px solid var(--line);
    background: var(--surface-chrome);
    transition: width var(--glide), bottom var(--glide), opacity var(--glide);
  }
  .lines::before {
    content: "";
    position: absolute;
    top: 11%;
    right: 24%;
    left: 16%;
    height: 50%;
    background: repeating-linear-gradient(var(--text-muted) 0 3px, transparent 3px 10px);
    opacity: 0.5;
  }
  .page {
    top: 0;
    right: 0;
    bottom: 0;
    left: var(--side);
    overflow: hidden;
    transition: left var(--glide), right var(--glide);
  }
  .page > span {
    position: absolute;
  }
  /* Home's search field, on the page's right edge and clear of a floating queue. */
  .field {
    top: 8%;
    right: 5%;
    width: 50%;
    height: 9%;
    border-radius: 4px;
    background: var(--well-deep);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--text-muted) 55%, transparent), inset 0 0 0 40px var(--tint);
    opacity: 0;
    transition: opacity var(--dur-state) var(--ease-in-out), right var(--glide), box-shadow var(--fade, 600ms) var(--ease-in-out);
  }
  /* Its lens. */
  .field::before {
    content: "";
    position: absolute;
    top: 50%;
    left: 5%;
    height: 42%;
    aspect-ratio: 1;
    transform: translateY(-50%);
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.5px var(--text-muted);
  }
  .search .field {
    opacity: 1;
  }
  .queue-floats:not(.acting) .field {
    right: 37%;
  }
  /* The covers keep their size; a narrower page cuts the rows, as a carousel does. */
  .cards {
    top: 9%;
    left: 5%;
    display: grid !important;
    grid-template-columns: repeat(4, 20.5%);
    gap: 9px 4%;
    width: 94%;
    transition: top var(--glide);
  }
  .search .cards {
    top: 26%;
  }
  .cards > span {
    aspect-ratio: 1;
    border-radius: 3px;
    background: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--quality-tier) 60%, var(--bg)));
    opacity: 0.85;
  }
  .queue-docks:not(.acting) .cards {
    grid-template-columns: repeat(4, 28%);
  }
  .cards > span:nth-child(even) {
    opacity: 0.6;
  }
  .cards > span:nth-child(n + 5) {
    opacity: 0.4;
  }
  .bar {
    right: 0;
    bottom: 0;
    left: 0;
    height: var(--bar);
    border-top: 1px solid var(--line);
    background: linear-gradient(var(--accent), var(--accent)) 0 0 / 42% 2px no-repeat, var(--player-veil);
    box-shadow: inset 0 0 0 40px var(--tint);
    transition: right var(--glide), bottom var(--glide), left var(--glide), border-radius var(--glide), box-shadow var(--fade, 600ms) var(--ease-in-out);
  }
  .bar::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    height: 56%;
    aspect-ratio: 1;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: var(--accent);
  }
  .queue {
    --lift: transparent;
    top: 0;
    right: 0;
    bottom: var(--bar);
    width: var(--queue);
    border: 0 solid var(--line);
    border-left-width: 1px;
    background: var(--surface-chrome);
    box-shadow: inset 0 0 0 120px var(--tint), 0 4px 14px var(--lift);
    opacity: 0;
    transition:
      top var(--glide), right var(--glide), bottom var(--glide), border-radius var(--glide), opacity var(--glide),
      transform var(--glide), box-shadow var(--fade, 600ms) var(--ease-in-out);
  }
  .queue-docks .queue,
  .queue-floats .queue {
    opacity: 1;
  }
  .queue-docks:not(.acting) .page {
    right: var(--queue);
  }
  .queue-floats .queue {
    --lift: rgb(0 0 0 / 0.35);
    top: var(--gap-y);
    right: var(--gap-x);
    bottom: calc(var(--bar) + var(--gap-y));
    border-width: 1px;
    border-radius: 6px;
    background: linear-gradient(var(--surface-float), var(--surface-float)), var(--bg);
  }
  /* A floating bar sits beside the sidebar, and beside the docked queue. */
  .bar-floats .side,
  .bar-floats .open,
  .bar-floats .queue {
    bottom: 0;
  }
  .bar-floats.queue-floats .queue {
    bottom: calc(var(--bar) + 2 * var(--gap-y));
  }
  .bar-floats .bar {
    right: var(--gap-x);
    bottom: var(--gap-y);
    left: calc(var(--side) + var(--gap-x));
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .bar-floats.queue-docks:not(.acting) .bar {
    right: calc(var(--queue) + var(--gap-x));
  }
  .bar-floats.alone .bar {
    left: var(--gap-x);
  }
  /* Panels on hover: the rail, and over it the sidebar it opens. */
  .open {
    width: var(--rail);
    background: linear-gradient(var(--surface-float), var(--surface-float)), var(--bg);
    box-shadow: 4px 0 12px rgb(0 0 0 / 0.35);
    opacity: 0;
  }
  .hover .side {
    width: var(--rail);
  }
  .hover .page {
    left: var(--rail);
  }
  .hover.bar-floats .bar {
    left: calc(var(--rail) + var(--gap-x));
  }
  .acting:not(.at-queue) .queue {
    transform: translateX(106%);
    opacity: 0;
  }
  /* Opened by the pointer it lies over the page, above a floating bar. */
  .at-queue .queue {
    background: linear-gradient(var(--surface-float), var(--surface-float)), var(--bg);
    transition-delay: var(--walk);
  }
  .bar-floats.at-queue .queue {
    bottom: calc(var(--bar) + 2 * var(--gap-y));
  }
  .at-side .open {
    width: var(--side);
    opacity: 1;
    transition-delay: var(--walk);
  }
  .pointer {
    position: absolute;
    top: 44%;
    left: 46%;
    fill: var(--text);
    stroke: var(--bg);
    stroke-width: 1.5;
    opacity: 0;
    transition: left var(--walk) var(--ease-in-out), opacity var(--dur-state) var(--ease-in-out);
  }
  .acting .pointer {
    opacity: 1;
  }
  .at-side .pointer {
    left: 1.5%;
  }
  .at-queue .pointer {
    left: 93%;
  }
  @media (prefers-reduced-motion: reduce) {
    .window,
    .window span,
    .pointer {
      transition: none;
    }
  }
</style>
