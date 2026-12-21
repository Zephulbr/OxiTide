<script lang="ts">
  import type { PanelStyle } from "../../../api";
  import type { CoverShape } from "../../../appearance.svelte";
  import MiniWindow from "./MiniWindow.svelte";

  /// Now Playing in miniature, with its artwork as a disc or a sleeve (`DiscArt`, `.art-sleeve`)
  /// at rest: the title under the cover, the lyrics beside it with one line lit, the player bar.
  /// The page has no sidebar. A disc has its grooves and the ring in the cover's second colour,
  /// a sleeve square corners.
  let { shape, bar }: { shape: CoverShape; bar?: PanelStyle } = $props();
</script>

<MiniWindow {bar}>
  <span class="art {shape}"></span>
  <span class="title"></span>
  <span class="lyrics">{#each { length: 5 } as _, i (i)}<span></span>{/each}</span>
</MiniWindow>

<style>
  span {
    display: block;
  }
  .art,
  .title,
  .lyrics {
    position: absolute;
  }
  .art {
    top: 11%;
    left: 14%;
    width: 36%;
    aspect-ratio: 1;
    background: linear-gradient(135deg, var(--accent) 20%, color-mix(in srgb, var(--accent) 35%, var(--bg)) 58%, var(--quality-tier));
    box-shadow: 0 3px 9px rgb(0 0 0 / 0.4);
  }
  .disc {
    border-radius: 50%;
    background:
      radial-gradient(circle closest-side, var(--bg) 0 20%, var(--quality-tier) 21% 28%, transparent 30%),
      repeating-radial-gradient(circle, rgb(0 0 0 / 0.2) 0 1px, transparent 1px 4px),
      linear-gradient(135deg, var(--accent) 20%, color-mix(in srgb, var(--accent) 35%, var(--bg)) 58%, var(--quality-tier));
  }
  .title {
    top: 76%;
    left: 20%;
    width: 24%;
    height: 4%;
    border-radius: 2px;
    background: var(--text);
    opacity: 0.8;
  }
  .lyrics {
    top: 18%;
    right: 6%;
    left: 62%;
    display: grid;
    gap: 5px;
  }
  .lyrics > span {
    width: 78%;
    height: 3px;
    border-radius: 2px;
    background: var(--text-muted);
    opacity: 0.45;
  }
  .lyrics > span:nth-child(even) {
    width: 56%;
  }
  /* The line being sung. */
  .lyrics > span:nth-child(3) {
    width: 100%;
    height: 4px;
    background: var(--text);
    opacity: 1;
  }
</style>
