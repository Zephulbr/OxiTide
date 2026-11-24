<script lang="ts">
  import Cover from "./Cover.svelte";
  import type { CoverSize } from "../artwork";

  /// An OxiTide playlist's cover (V2-D21): it has no image of its own, so it shows
  /// the art of its first entries. Four different covers make a 2×2 mosaic; fewer
  /// show the first one whole; none shows the cover fallback.
  let {
    arts,
    size = 320,
    radius = 6,
    alt = "",
  }: {
    /// The entries' art refs in playlist order; repeats and gaps are fine.
    arts: readonly (string | null | undefined)[];
    size?: CoverSize;
    radius?: number;
    alt?: string;
  } = $props();

  const distinct = $derived.by(() => {
    const seen: string[] = [];
    for (const art of arts) {
      if (art && !seen.includes(art)) seen.push(art);
      if (seen.length === 4) break;
    }
    return seen;
  });
</script>

{#if distinct.length >= 4}
  <div class="mosaic" style:border-radius="{radius}px" role="img" aria-label={alt}>
    {#each distinct as art (art)}
      <Cover uuid={art} size={size > 320 ? 320 : size} radius={0} />
    {/each}
  </div>
{:else}
  <Cover uuid={distinct[0]} {size} {radius} {alt} />
{/if}

<style>
  .mosaic {
    display: grid;
    grid-template-columns: 1fr 1fr;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    background: var(--surface-2);
  }
</style>
