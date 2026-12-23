<script lang="ts">
  import { appearance } from "../appearance.svelte";

  /// The SVG filter glass.css points `--panel-glass` at. Mounted once, outside every view, so the
  /// panels of any shell find it. After the blur it lays the room colour under the copy, then holds
  /// it to mid grey on the text's side.
  ///
  /// The cap is one straight line per channel, which keeps a cover's hue. A curve with a knee
  /// flattens the bright channels together: orange came out olive and sky blue teal.
  const cap = $derived(appearance.resolvedTheme === "light" ? ".5 1" : "0 .5");
</script>

<svg width="0" height="0" aria-hidden="true">
  <filter id="glass-panel" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB">
    <feFlood class="room" result="room" />
    <feMerge>
      <feMergeNode in="room" />
      <feMergeNode in="SourceGraphic" />
    </feMerge>
    <feComponentTransfer>
      <feFuncR type="table" tableValues={cap} />
      <feFuncG type="table" tableValues={cap} />
      <feFuncB type="table" tableValues={cap} />
    </feComponentTransfer>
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
