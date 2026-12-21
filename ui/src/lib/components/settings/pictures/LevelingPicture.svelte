<script lang="ts">
  import type { ReplayGainMode } from "../../../api";
  import { LEVEL_ALBUM, levelBars } from "../../../settingsPictures";

  /// Two albums' tracks as loudness bars, moved the way the chosen ReplayGain mode moves them.
  let { mode }: { mode: ReplayGainMode } = $props();
</script>

<span class="bars">
  {#each levelBars(mode) as level, i (i)}
    <span class:second={i >= LEVEL_ALBUM} class:apart={i === LEVEL_ALBUM} style:transform="scaleY({level})"></span>
  {/each}
</span>

<style>
  .bars {
    display: flex;
    gap: 5px;
    height: 64px;
    padding: 0 6px;
  }
  .bars > span {
    flex: 1;
    border-radius: 3px 3px 1px 1px;
    background: var(--accent);
    transform-origin: bottom;
    transition: transform var(--dur-view) var(--ease-in-out);
  }
  .bars > .second {
    background: var(--text-muted);
  }
  .bars > .apart {
    margin-left: 14px;
  }
</style>