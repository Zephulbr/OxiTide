<script lang="ts">
  import type { CoverShape } from "../../../appearance.svelte";

  /// Now Playing's artwork as a disc or a sleeve (`DiscArt`, `.art-sleeve`), at rest: a disc has
  /// its grooves and the ring in the cover's second colour, a sleeve square corners.
  let { shape }: { shape: CoverShape } = $props();
</script>

<span class="art {shape}"></span>

<style>
  .art {
    display: block;
    width: min(72px, 100%);
    aspect-ratio: 1;
    margin: 4px auto 3px;
    background: linear-gradient(135deg, var(--accent) 20%, color-mix(in srgb, var(--accent) 35%, var(--bg)) 58%, var(--quality-tier));
    box-shadow: var(--shadow-cover);
  }
  .disc {
    border-radius: 50%;
    background:
      radial-gradient(circle closest-side, var(--bg) 0 20%, var(--quality-tier) 21% 26%, transparent 27%),
      repeating-radial-gradient(circle, rgb(0 0 0 / 0.2) 0 1px, transparent 1px 4px),
      linear-gradient(135deg, var(--accent) 20%, color-mix(in srgb, var(--accent) 35%, var(--bg)) 58%, var(--quality-tier));
  }
</style>