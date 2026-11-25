<script lang="ts">
  import type { CoverSize } from "../artwork";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// A mix's cover: up to four of its tracks' covers laid out as one square. One cover
  /// fills it; none draws `Cover`'s placeholder. The layout is CSS only (a class per
  /// count), so a resize never re-lays it out in script.
  let {
    covers,
    size = 320,
    label = "",
  }: {
    covers: readonly ArtRef[];
    /// The size `Cover` asks the artwork for.
    size?: CoverSize;
    /// Accessible name of the whole mosaic; empty when a caption already names it.
    label?: string;
  } = $props();

  const shown = $derived(covers.slice(0, 4));
  const count = $derived(Math.max(1, shown.length));
</script>

<span class="mosaic n{count}" role={label ? "img" : undefined} aria-label={label || undefined}>
  {#if shown.length === 0}
    <span class="cell"><Cover uuid={null} {size} radius={0} /></span>
  {:else}
    {#each shown as ref, i (`${i}:${ref}`)}
      <span class="cell"><Cover uuid={ref} size={count === 1 ? size : 160} radius={0} /></span>
    {/each}
  {/if}
</span>

<style>
  .mosaic {
    display: grid;
    width: 100%;
    aspect-ratio: 1;
    gap: 1px;
    overflow: hidden;
    background: var(--line);
  }
  .n2 {
    grid-template-columns: 1fr 1fr;
  }
  .n3 {
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }
  .n3 .cell:first-child {
    grid-row: 1 / span 2;
  }
  .n4 {
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }
  .cell {
    display: block;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  /* A cell is not square in the two- and three-cover layouts: the cover crops to it. */
  .cell :global(.cover) {
    width: 100%;
    height: 100%;
    aspect-ratio: auto;
  }
  .n1 .cell :global(.cover) {
    aspect-ratio: 1;
  }
</style>
