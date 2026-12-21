<script lang="ts">
  import { crossfadePaths, FADE_BOX } from "../../../settingsPictures";

  /// One track fading into the next over the chosen length (SP-D11: two tracks, one seam).
  let { durationMs }: { durationMs: number } = $props();

  const paths = $derived(crossfadePaths(durationMs));
</script>

<div class="well" aria-hidden="true">
  <svg viewBox="0 0 {FADE_BOX.width} {FADE_BOX.height}" preserveAspectRatio="none">
    <path class="out" d={paths.out} />
    <path class="into" d={paths.into} />
  </svg>
</div>

<style>
  .well {
    padding: 6px 8px;
    border-radius: var(--radius-control);
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  svg {
    display: block;
    width: 100%;
    height: 60px;
  }
  path {
    stroke-width: 1.5;
    vector-effect: non-scaling-stroke;
    fill-opacity: 0.28;
  }
  .out {
    fill: var(--accent);
    stroke: var(--accent);
  }
  .into {
    fill: var(--text-muted);
    stroke: var(--text-muted);
  }
  /* Windows contrast themes (A-3): the outlines carry the shape. */
  @media (forced-colors: active) {
    .well {
      forced-color-adjust: none;
      outline: 1px solid GrayText;
    }
  }
</style>