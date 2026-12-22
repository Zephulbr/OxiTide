<script lang="ts">
  import type { LocalMixShelf } from "../api";
  import type { CoverSize } from "../artwork";
  import FlowCover from "./FlowCover.svelte";
  import MixMosaic from "./MixMosaic.svelte";
  import SeedCover from "./SeedCover.svelte";

  /// A local mix's cover, by what the mix is: a flow is a wave, *Similar vibe* puts its song
  /// in front, every other mix is the mosaic of its covers. The one place that chooses, for
  /// the cards and the mix's own page.
  let {
    mix,
    size = 320,
    label = "",
  }: {
    mix: Pick<LocalMixShelf, "kind" | "parts" | "covers">;
    /// The size a lone cover asks the artwork for.
    size?: CoverSize;
    /// Accessible name; empty when a caption already names the mix.
    label?: string;
  } = $props();
</script>

{#if mix.kind === "flow" || (mix.kind === "similar" && mix.covers.length > 1)}
  <span role={label ? "img" : undefined} aria-label={label || undefined}>
    {#if mix.kind === "flow"}
      <FlowCover band={mix.parts.band ?? "steady"} covers={mix.covers} />
    {:else}
      <SeedCover covers={mix.covers} />
    {/if}
  </span>
{:else}
  <MixMosaic covers={mix.covers} {size} {label} />
{/if}

<style>
  span {
    display: block;
  }
</style>
