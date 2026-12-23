<script lang="ts">
  import { appearance } from "../appearance.svelte";

  /// The SVG filters glass.css points at. Mounted once, outside every view, so the panels of any
  /// shell find them.
  ///
  /// `#glass-frost` (`--glass-frost`, over a window material) lays a solid ground (`--glass-ground`)
  /// under the blurred copy of the page, which is see-through there, so the sharp page does not show
  /// through it.
  ///
  /// `#glass-panel` (`--panel-glass`, the floating panels) does the same with the room colour, then
  /// holds bright covers down to mid grey, so they never wash out the text.
  ///
  /// In dark, the hold is black laid over the copy, half as opaque as the copy is bright: white goes
  /// to mid grey, a dark page stays nearly as it is, and a colour keeps its hue. Halving every
  /// channel instead made the panels darker than the page at any dim (owner, 2026-12-23), and a
  /// curve per channel turned orange olive and sky blue teal.
  ///
  /// Over a material the panels have a filter each (`#glass-panel-acrylic`, `-mica`; the Settings
  /// pictures show both at once), on that material's grey. Their ground is much lighter than the room,
  /// so their hold starts later and ends stronger: up to a quarter of white, where the glass itself
  /// lies, nothing changes, and white goes to 38 %. Text over a white cover keeps its contrast.
  ///
  /// Light still halves each channel's way to white, until its own pass.
  const light = $derived(appearance.resolvedTheme === "light");
</script>

<svg width="0" height="0" aria-hidden="true">
  <filter id="glass-frost" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB">
    <feFlood class="ground" result="ground" />
    <feMerge>
      <feMergeNode in="ground" />
      <feMergeNode in="SourceGraphic" />
    </feMerge>
  </filter>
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
  {#each ["acrylic", "mica"] as const as material (material)}
    <filter id="glass-panel-{material}" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB">
      <feFlood class={material} result="ground" />
      <feMerge result="page">
        <feMergeNode in="ground" />
        <feMergeNode in="SourceGraphic" />
      </feMerge>
      {#if light}
        <feComponentTransfer in="page">
          <feFuncR type="table" tableValues=".5 1" />
          <feFuncG type="table" tableValues=".5 1" />
          <feFuncB type="table" tableValues=".5 1" />
        </feComponentTransfer>
      {:else}
        <feColorMatrix in="page" result="luma" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  .2126 .7152 .0722 0 0" />
        <feComponentTransfer in="luma" result="shade">
          <feFuncA type="table" tableValues="0 0 .415 .553 .622" />
        </feComponentTransfer>
        <feMerge>
          <feMergeNode in="page" />
          <feMergeNode in="shade" />
        </feMerge>
      {/if}
    </filter>
  {/each}
</svg>

<style>
  svg {
    position: absolute;
  }
  .room {
    flood-color: var(--bg);
  }
  .ground {
    flood-color: var(--glass-ground, var(--bg));
  }
  .acrylic {
    flood-color: var(--ground-acrylic, var(--bg));
  }
  .mica {
    flood-color: var(--ground-mica, var(--bg));
  }
</style>
