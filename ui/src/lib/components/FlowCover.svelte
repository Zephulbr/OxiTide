<script lang="ts">
  import type { LocalSoundMixBand } from "../api";
  import { FLOW_BOX, flowHills } from "../flowWave";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// A flow mix's cover (V2-D15): its band as one bright wave in the band's own colour, the
  /// nearest ridge of a land of the same waves running back behind it, with three of its
  /// covers small in the corner. It is a picture, like any cover: dark in the light theme too.
  /// Everything is drawn, not filtered: a hill is a shaded shape under a thin line, the
  /// ridge's glow and the shadow behind it are wider, fainter strokes of its own line.
  let { band, covers }: { band: LocalSoundMixBand; covers: readonly ArtRef[] } = $props();

  const uid = $props.id();
  const hills = $derived(flowHills(band));
  const ridge = $derived(hills[hills.length - 1]);
  const minis = $derived(covers.slice(0, 3));

  const SHADOW = [15, 11, 7];
  const GLOW = [12, 9.5, 7, 4.5];
</script>

<span class="flow {band}">
  <svg viewBox="0 0 {FLOW_BOX} {FLOW_BOX}" aria-hidden="true">
    {#each hills.slice(0, -1) as hill, i (i)}
      <g class="hill" style:--near={hill.near}>
        <linearGradient id="{uid}-{i}" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={hill.crest} y2={hill.foot}>
          <stop class="crest" /><stop class="foot" offset="1" />
        </linearGradient>
        <path class="body" d={hill.body} fill="url(#{uid}-{i})" />
        <path class="edge" d={hill.line} stroke-width={0.5 + 0.7 * hill.near} />
      </g>
    {/each}
    <g class="ridge">
      <linearGradient id="{uid}-ridge" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={ridge.crest} y2={FLOW_BOX}>
        <stop class="lit" /><stop class="dim" offset="0.5" /><stop class="base" offset="1" />
      </linearGradient>
      {#each SHADOW as width (width)}
        <path class="shadow" d={ridge.line} stroke-width={width} transform="translate(0 -3)" />
      {/each}
      <path class="body" d={ridge.body} fill="url(#{uid}-ridge)" />
      {#each GLOW as width (width)}
        <path class="glow" d={ridge.line} stroke-width={width} />
      {/each}
      <path class="line" d={ridge.line} stroke-width="2.8" />
      <path class="light" d={ridge.line} stroke-width="1.1" transform="translate(-0.2 -0.5)" />
    </g>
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
    background: linear-gradient(160deg, oklch(0.33 0.06 var(--flow-hue)), oklch(0.24 0.04 var(--flow-hue)) 60%);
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
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  /* A hill is lit on its crests and dark in its valleys, and fainter with distance. */
  .crest {
    stop-color: oklch(calc(0.3 + 0.17 * var(--near)) calc(0.055 + 0.055 * var(--near)) var(--flow-hue));
  }
  .foot {
    stop-color: oklch(calc(0.235 + 0.015 * var(--near)) calc(0.04 + 0.012 * var(--near)) var(--flow-hue));
  }
  .edge {
    stroke: oklch(calc(0.42 + 0.24 * var(--near)) calc(0.065 + 0.045 * var(--near)) var(--flow-hue));
  }
  /* The ridge: its shadow on the hills behind, the ground it lights, and its line. */
  .shadow {
    stroke: rgb(0 0 0 / 0.11);
  }
  .lit {
    stop-color: oklch(0.42 0.085 var(--flow-hue));
  }
  .dim {
    stop-color: oklch(0.3 0.06 var(--flow-hue));
  }
  .base {
    stop-color: oklch(0.32 0.07 var(--flow-hue));
  }
  .glow {
    stroke: oklch(0.8 0.12 var(--flow-hue) / 0.075);
  }
  .line {
    stroke: oklch(0.8 0.125 var(--flow-hue));
  }
  .light {
    stroke: oklch(0.93 0.065 var(--flow-hue));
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
