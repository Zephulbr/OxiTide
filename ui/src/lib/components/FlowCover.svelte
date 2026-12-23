<script lang="ts">
  import type { LocalSoundMixBand } from "../api";
  import { FLOW_BOX, flowHills } from "../flowWave";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// A flow mix's cover (V2-D15): its band as a landscape of waves in the band's own colour,
  /// rows of one line running back into the distance, with three of its covers small in the
  /// corner. It is a picture, like any cover: dark in the light theme too. The depth is drawn,
  /// not filtered: each row is a filled shape that hides the ones behind it, under its line,
  /// and nearer rows are brighter and thicker.
  let { band, covers }: { band: LocalSoundMixBand; covers: readonly ArtRef[] } = $props();

  const hills = $derived(flowHills(band));
  const minis = $derived(covers.slice(0, 3));
</script>

<span class="flow {band}">
  <svg viewBox="0 0 {FLOW_BOX} {FLOW_BOX}" aria-hidden="true">
    {#each hills as hill, i (i)}
      <g style:--near={hill.near}>
        <path class="body" d={hill.body} />
        <path class="line" d={hill.line} stroke-width={0.5 + 1.5 * hill.near ** 1.6} />
      </g>
    {/each}
  </svg>
  {#if minis.length > 0}
    <span class="minis">
      {#each minis as ref (ref)}<span class="mini"><Cover uuid={ref} size={80} radius={5} /></span>{/each}
    </span>
  {/if}
</span>

<style>
  .flow {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    background:
      radial-gradient(120% 90% at 50% 100%, oklch(0.42 0.09 var(--flow-hue) / 0.75), transparent 72%),
      linear-gradient(160deg, oklch(0.33 0.06 var(--flow-hue)), oklch(0.2 0.03 var(--flow-hue)));
  }
  .calm {
    --flow-hue: var(--flow-calm);
  }
  .steady {
    --flow-hue: var(--flow-steady);
  }
  .lively {
    --flow-hue: var(--flow-lively);
  }
  /* The rows fade out at both edges, so they pass through the picture. */
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
    mask: linear-gradient(90deg, transparent, #000 14% 86%, transparent);
  }
  /* Fainter with distance. */
  .body {
    fill: oklch(calc(0.2 + 0.07 * var(--near)) calc(0.03 + 0.03 * var(--near)) var(--flow-hue));
  }
  .line {
    stroke: oklch(calc(0.4 + 0.46 * var(--near)) calc(0.05 + 0.07 * var(--near)) var(--flow-hue));
  }
  /* The covers are a fifth of the picture, whatever size it is drawn at. */
  .minis {
    position: absolute;
    bottom: 6.5%;
    left: 6.5%;
    display: flex;
    width: 47%;
  }
  .mini {
    flex: 0 0 40%;
    border-radius: 5px;
    box-shadow:
      0 0 0 1.5px oklch(0.24 0.04 var(--flow-hue)),
      0 2px 5px rgb(0 0 0 / 0.45);
  }
  .mini + .mini {
    margin-left: -10%;
  }
</style>
