<script lang="ts">
  import type { InstrumentTone, PanelStyle } from "../../../api";

  /// OxiTide's window in miniature, from its real proportions (a 1280 x 800 window: the 248px
  /// sidebar, the 320px queue, the 80px player bar, the 12px float gap). It shows either the
  /// window as it is set now (Window layout) or another look (the Mode and Tone tiles): with
  /// `look`, the element carries that look's `data-*` attributes, so it draws with that look's
  /// real tokens (`data-sample`, tokens.css), and only the cover's colours come from the page.
  let {
    look,
    bar = "docked",
    queue = null,
    hover = false,
    search = false,
  }: {
    look?: { mode: "atmosphere" | "instrument"; tone?: InstrumentTone; theme: "dark" | "light" };
    bar?: PanelStyle;
    /// The open queue's style; null draws it closed.
    queue?: PanelStyle | null;
    /// "Expand panels on hover": the sidebar as a rail, open over the page under the pointer.
    hover?: boolean;
    search?: boolean;
  } = $props();
</script>

<span
  class="window"
  class:bar-floats={bar === "floating"}
  class:queue-docks={queue === "docked"}
  class:queue-floats={queue === "floating"}
  class:hover
  class:search
  data-sample={look ? "" : undefined}
  data-mode={look?.mode}
  data-tone={look?.tone}
  data-theme={look?.theme}
  style:--dyn-primary={look ? "inherit" : undefined}
  style:--dyn-on-primary={look ? "inherit" : undefined}
  style:--dyn-tertiary={look ? "inherit" : undefined}
>
  <span class="wash"></span>
  <span class="side lines"></span>
  <span class="page">
    <span class="greeting"></span>
    <span class="field"></span>
    <span class="cards"><span></span><span></span><span></span><span></span></span>
  </span>
  <span class="queue lines"></span>
  <span class="bar"></span>
  <span class="open lines"></span>
  <svg class="pointer" viewBox="0 0 24 24" width="13" height="13"><path d="M5 2l14 11-6.5.8L9 20z" /></svg>
</span>

<style>
  .window {
    --side: 19%;
    --queue: 25%;
    --bar: 10%;
    /* The float gap is 1.5% of the height; a little more, so it shows at this size. */
    --gap-x: 1.6%;
    --gap-y: 2.6%;
    --glide: var(--dur-view) var(--ease-in-out);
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
    transition: width var(--glide), bottom var(--glide);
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
    left: 6%;
  }
  .greeting {
    top: 9%;
    width: 34%;
    height: 6%;
    border-radius: 2px;
    background: var(--text);
    opacity: 0.75;
  }
  .field {
    top: 20%;
    width: 58%;
    height: 8%;
    border-radius: 4px;
    background: var(--well-deep);
    box-shadow: inset 0 0 0 1px var(--line);
    opacity: 0;
    transition: opacity var(--dur-state) var(--ease-in-out);
  }
  .search .field {
    opacity: 1;
  }
  /* The covers keep their size; a narrower page cuts the row, as a carousel does. */
  .cards {
    top: 25%;
    display: flex !important;
    gap: 4%;
    width: 94%;
    transition: top var(--glide);
  }
  .search .cards {
    top: 36%;
  }
  .cards > span {
    flex: 0 0 20.5%;
    aspect-ratio: 1;
    border-radius: 3px;
    background: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--quality-tier) 60%, var(--bg)));
    opacity: 0.85;
  }
  .queue-docks .cards > span {
    flex-basis: 28%;
  }
  .cards > span:nth-child(even) {
    opacity: 0.6;
  }
  .bar {
    right: 0;
    bottom: 0;
    left: 0;
    height: var(--bar);
    border-top: 1px solid var(--line);
    background: linear-gradient(var(--accent), var(--accent)) 0 0 / 42% 2px no-repeat, var(--player-veil);
    transition: right var(--glide), bottom var(--glide), left var(--glide), border-radius var(--glide);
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
    top: 0;
    right: 0;
    bottom: var(--bar);
    width: var(--queue);
    border: 0 solid var(--line);
    border-left-width: 1px;
    background: var(--surface-chrome);
    opacity: 0;
    transition: top var(--glide), right var(--glide), bottom var(--glide), border-radius var(--glide);
  }
  .queue-docks .queue,
  .queue-floats .queue {
    opacity: 1;
  }
  .queue-docks .page {
    right: var(--queue);
  }
  .queue-floats .queue {
    top: var(--gap-y);
    right: var(--gap-x);
    bottom: calc(var(--bar) + var(--gap-y));
    border-width: 1px;
    border-radius: 6px;
    background: linear-gradient(var(--surface-float), var(--surface-float)), var(--bg);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.35);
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
  .bar-floats.queue-docks .bar {
    right: calc(var(--queue) + var(--gap-x));
  }
  .open {
    background: linear-gradient(var(--surface-float), var(--surface-float)), var(--bg);
    box-shadow: 4px 0 12px rgb(0 0 0 / 0.35);
    opacity: 0;
  }
  .pointer {
    position: absolute;
    top: 46%;
    left: 3%;
    fill: var(--text);
    stroke: var(--bg);
    stroke-width: 1.5;
    opacity: 0;
  }
  .hover .open,
  .hover .pointer {
    opacity: 1;
  }
  .hover .side {
    width: 5%;
  }
  .hover .page {
    left: 5%;
  }
  .hover.bar-floats .bar {
    left: calc(5% + var(--gap-x));
  }
  @media (prefers-reduced-motion: reduce) {
    .window,
    .window span {
      transition: none;
    }
  }
</style>