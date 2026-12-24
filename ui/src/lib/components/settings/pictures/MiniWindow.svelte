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
  import { deskStyle } from "../../../deskTone";
  import type { DeskTone, InstrumentTone, PanelGlass, PanelStyle, ShownMaterial } from "../../../api";
  import DeskPicture from "./DeskPicture.svelte";
  import GrainPicture from "./GrainPicture.svelte";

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
    close = false,
    glass,
    desk,
    children,
  }: {
    /// `desk`: the Desktop tone's colours, which no stylesheet has.
    look?: { mode: "atmosphere" | "instrument"; tone?: InstrumentTone; theme: "dark" | "light"; desk?: DeskTone | null };
    bar?: PanelStyle;
    /// The open queue's style; null draws it closed.
    queue?: PanelStyle | null;
    /// "Expand panels on hover": the sidebar is a rail. Turning it on acts it out once
    /// (`HOVER_STEPS`), and so does the pointer over the picture.
    hover?: boolean;
    /// The search field at the top right of Home.
    search?: boolean;
    /// Drawn at the proportions of a 1000 x 625 window, so the panels are larger, with covers and
    /// text for them to lie over (Window layout; owner, 2026-12-22).
    close?: boolean;
    /// The floating panels' real glass at the picture's scale, and the grain over it all.
    glass?: PanelGlass & { grain: boolean };
    /// Glass mode: the window lies on a made-up desktop, behind its material and its tint (a CSS
    /// colour, and its alpha in percent).
    desk?: { material: ShownMaterial; tintColor: string; tint: number };
    /// Another page in place of Home; it has the window to itself, as Now Playing does.
    children?: Snippet;
  } = $props();

  type Part = "bar" | "queue" | "search" | "glass";
  /// A new object for each change, so a second one starts the time again.
  let lit = $state.raw<{ part: Part } | null>(null);
  /// The step of `HOVER_STEPS` being shown, or -1.
  let step = $state(-1);
  const act = $derived(HOVER_STEPS[step]?.at);

  /// Dim and blur as one value: a change of either lights the glass panels' edges. Empty without
  /// glass, so a mode that brings it or takes it away lights nothing.
  const pane = $derived(glass ? `${glass.dim}/${glass.blur}` : "");
  let before = untrack(() => ({ bar, queue, search, hover, glass: pane }));
  $effect.pre(() => {
    const now = { bar, queue, search, hover, glass: pane };
    untrack(() => {
      const part = (["bar", "queue", "search", "glass"] as const).find(
        (key) => now[key] !== before[key] && now[key] !== "" && before[key] !== "",
      );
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

{#snippet view()}
<span
  class="window"
  class:close
  class:glassy={glass !== undefined}
  class:see={desk !== undefined}
  style:--wash-color={desk?.tintColor}
  style:--wash-pct={desk ? `${desk.tint}%` : undefined}
  class:peek={hover && lit?.part === "glass"}
  style:--dim={glass ? `${glass.dim}%` : undefined}
  style:--blur={glass?.blur}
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
  style={look?.desk ? deskStyle(look.desk) : undefined}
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
      <span class="cards">{#each { length: close ? 10 : 8 } as _, i (i)}<span></span>{/each}</span>
      {#if close}<span class="rows"></span>{/if}
    </span>
    <span class="queue lines"></span>
  {/if}
  <span class="bar"></span>
  {#if !children}
    <span class="open lines"></span>
    <svg class="pointer" viewBox="0 0 24 24" width="15" height="15"><path d="M5 2l14 11-6.5.8L9 20z" /></svg>
  {/if}
  {#if glass?.grain}<GrainPicture />{/if}
</span>
{/snippet}

{#if desk}
  <span class="frame">
    {#if desk.material !== "mica"}<span class="behind"><DeskPicture bare={desk.material === "wallpaper"} /></span>{/if}
    <span class="shade" class:see-through={desk.material !== "mica"}></span>
    {@render view()}
  </span>
{:else}
  {@render view()}
{/if}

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
  /* The window at 1000 x 625. `--u` is one of its pixels. */
  .window.close {
    --side: 24.8%;
    --rail: 6.4%;
    --queue: 32%;
    --bar: 12.8%;
    --gap-x: 1.2%;
    --gap-y: 1.9%;
    --u: calc(100cqw / 1000);
    container-type: inline-size;
  }
  .window.close .cards,
  .window.close.queue-docks:not(.acting) .cards {
    top: calc(var(--u) * 37);
    left: calc(var(--u) * 32);
    grid-template-columns: repeat(5, calc(var(--u) * 168));
    gap: calc(var(--u) * 32);
    width: auto;
  }
  .window.close.search .cards,
  .window.close.search.queue-docks:not(.acting) .cards {
    top: calc(var(--u) * 104);
  }
  /* Other covers, so what lies behind the panels has colours of its own. */
  .window.close .cards > span {
    opacity: 1;
  }
  .close .cards > span:nth-child(3n + 2) {
    background: linear-gradient(200deg, #d8dde0, #6d8f98);
  }
  .close .cards > span:nth-child(4n) {
    background: linear-gradient(160deg, #c6525d, #40233e);
  }
  .close .cards > span:nth-child(7) {
    background: linear-gradient(200deg, #e9c46a, #8f5a2c);
  }
  .rows {
    --rest: transparent 0 calc(var(--u) * 56);
    top: calc(var(--u) * 440);
    right: calc(var(--u) * 12);
    bottom: 0;
    left: calc(var(--u) * 32);
    overflow: hidden;
    background:
      repeating-linear-gradient(var(--text) 0 calc(var(--u) * 14), var(--rest)) 0 0 / 30% 100% no-repeat,
      repeating-linear-gradient(var(--text-muted) 0 calc(var(--u) * 14), var(--rest)) 56% 0 / 20% 100% no-repeat,
      repeating-linear-gradient(var(--text-muted) 0 calc(var(--u) * 14), var(--rest)) 92% 0 / 14% 100% no-repeat;
    opacity: 0.8;
    transition: top var(--glide);
  }
  .search .rows {
    top: calc(var(--u) * 506);
  }
  .window.close .field {
    top: calc(var(--u) * 28);
    right: calc(var(--u) * 32);
    width: calc(var(--u) * 260);
    height: calc(var(--u) * 48);
  }
  .window.close.queue-floats:not(.acting) .field {
    right: calc(var(--u) * 364);
  }
  /* The panels' real glass (glass.css), at the picture's scale. */
  .glassy .bar,
  .glassy .open,
  .glassy.queue-floats .queue,
  .glassy.at-queue .queue {
    --pane: color-mix(in srgb, var(--panel-shade, var(--bg)) var(--dim), transparent);
    background: var(--pane);
    backdrop-filter: blur(calc(var(--u) * var(--blur))) saturate(1.6) var(--panel-hold, url(#glass-panel));
  }
  .glassy .bar {
    background: linear-gradient(var(--accent), var(--accent)) 0 0 / 42% 2px no-repeat, var(--pane);
  }
  .glassy[data-lit="glass"] .bar,
  .glassy[data-lit="glass"] .open,
  .glassy[data-lit="glass"].queue-floats .queue {
    --fade: var(--dur-micro);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .open {
    transition: width var(--glide), bottom var(--glide), opacity var(--glide), box-shadow var(--fade, 600ms) var(--ease-in-out);
  }
  .peek .open {
    width: var(--side);
    opacity: 1;
  }
  /* Glass mode: the window is a layer of its own over the desktop, as the see-through page is, so
     the panels blur only what is in it. */
  .frame {
    position: relative;
    display: block;
    overflow: hidden;
    contain: layout paint;
    border-radius: 6px;
    background: var(--bg);
  }
  .frame > span {
    display: block;
  }
  .behind {
    position: absolute;
    inset: 0;
    transform: scale(1.12);
    filter: blur(17px);
  }
  .shade {
    position: absolute;
    inset: 0;
    background: #28262f;
  }
  .shade.see-through {
    background: rgb(36 36 39 / 0.7);
  }
  :global(:root[data-theme="light"]) .shade {
    background: #f4f1f3;
  }
  :global(:root[data-theme="light"]) .shade.see-through {
    background: rgb(211 211 213 / 0.64);
  }
  .window.see {
    background: color-mix(in srgb, var(--wash-color) var(--wash-pct), transparent);
    opacity: 0.999;
  }
  .see .wash {
    display: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .window,
    .window span,
    .pointer {
      transition: none;
    }
  }
</style>
