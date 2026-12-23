<script lang="ts">
  import { appearance } from "../appearance.svelte";

  /// The SVG filter glass.css points `--panel-glass` at. Mounted once, outside every view, so the
  /// panels of any shell find it. After the blur it lays the room colour under the copy, then holds
  /// bright covers down to mid grey, so they never wash out the text.
  ///
  /// In dark, the hold is black laid over the copy, half as opaque as the copy is bright: white goes
  /// to mid grey, a dark page stays nearly as it is, and a colour keeps its hue. Halving every
  /// channel instead made the panels darker than the page at any dim (owner, 2026-12-23), and a
  /// curve per channel turned orange olive and sky blue teal.
  ///
  /// Light still halves each channel's way to white, until its own pass.
  const light = $derived(appearance.resolvedTheme === "light");
</script>

<svg width="0" height="0" aria-hidden="true">
  <filter id="glass-panel" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB">
    <feFlood class="room" result="room" />
    <feMerge result="page">
      <feMergeNode in="room" />
      <feMergeNode in="SourceGraphic" />
    </feMerge>
    {#if light}
      <feComponentTransfer in="page">
        <feFuncR type="table" tableValues=".5 1" />
        <feFuncG type="table" tableValues=".5 1" />
        <feFuncB type="table" tableValues=".5 1" />
      </feComponentTransfer>
    {:else}
      <feColorMatrix in="page" result="shade" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  .1063 .3576 .0361 0 0" />
      <feMerge>
        <feMergeNode in="page" />
        <feMergeNode in="shade" />
      </feMerge>
    {/if}
  </filter>
</svg>

<style>
  svg {
    position: absolute;
  }
  .room {
    flood-color: var(--bg);
  }
</style>
