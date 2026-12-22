<script lang="ts">
  import type { LocalSoundMixBand } from "../api";
  import { FLOW_BOX, flowCords } from "../flowWave";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// A flow mix's cover (V2-D15): its band as a wave of round cords in the band's own colour,
  /// with three of its covers small in the corner. It is a picture, like any cover: dark in
  /// the light theme too. The roundness is drawn, not filtered: each cord is a few strokes one
  /// on the other, narrower and lighter towards the light, over a soft shadow of wider ones.
  let { band, covers }: { band: LocalSoundMixBand; covers: readonly ArtRef[] } = $props();

  const cords = $derived(flowCords(band));
  const minis = $derived(covers.slice(0, 3));

  /// The shadow's strokes, widest first, as multiples of the cord.
  const SHADE = [2.6, 2.1, 1.6, 1.1];
  /// The cord's strokes: 0 its dark edge, 1 the highlight.
  const RINGS = [0, 0.17, 0.33, 0.5, 0.67, 0.83, 1];
</script>

<span class="flow {band}">
  <svg viewBox="0 0 {FLOW_BOX} {FLOW_BOX}" aria-hidden="true">
    {#each cords as cord, depth (depth)}
      <g class="cord d{depth}">
        {#each SHADE as width (width)}
          <path
            class="shade"
            d={cord.path}
            stroke-width={cord.width * width}
            transform="translate({1.6 * cord.scale} {3 + 4 * cord.scale})"
          />
        {/each}
        {#each RINGS as ring (ring)}
          <path
            class="ring"
            style:--ring-at={ring}
            d={cord.path}
            stroke-width={cord.width * (1 - 0.8 * ring)}
            transform="translate({-0.1 * cord.width * ring} {-0.24 * cord.width * ring})"
          />
        {/each}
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
  /* The lines fade out at both edges, so they pass through the picture. */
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
  .shade {
    stroke: rgb(0 0 0 / 0.085);
  }
  /* A cord's edge, how much lighter its highlight is, and its colour: fainter with distance. */
  .d0 {
    --edge: 0.27;
    --lift: 0.23;
    --chroma: 0.065;
  }
  .d1 {
    --edge: 0.33;
    --lift: 0.36;
    --chroma: 0.09;
  }
  .d2 {
    --edge: 0.42;
    --lift: 0.5;
    --chroma: 0.12;
  }
  .ring {
    stroke: oklch(
      calc(var(--edge) + var(--lift) * var(--ring-at))
        calc(var(--chroma) * (1.15 - 0.6 * var(--ring-at) * var(--ring-at))) var(--flow-hue)
    );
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
