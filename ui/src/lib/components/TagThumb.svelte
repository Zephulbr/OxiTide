<script lang="ts">
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  /// The picture of a tag health row: its album's cover, up to three covers in a small stack
  /// for something the whole library shares, or a dashed place for a cover that is missing.
  /// The row's text says what it is, so the picture has no name of its own.
  let { art, size = 44 }: { art: readonly ArtRef[]; size?: 34 | 44 | 58 } = $props();

  const shown = $derived(art.slice(0, 3));
</script>

<span class="thumb" class:stack={shown.length > 1} class:empty={shown.length === 0} style:--thumb={`${size}px`} aria-hidden="true">
  {#if shown.length === 0}
    <Icon name="image" size={18} />
  {:else}
    {#each shown as ref (ref)}
      <span class="cell"><Cover uuid={ref} size={80} radius={5} /></span>
    {/each}
  {/if}
</span>

<style>
  .thumb {
    position: relative;
    display: block;
    flex: none;
    width: var(--thumb);
    height: var(--thumb);
  }
  .cell {
    display: block;
    border-radius: 5px;
    box-shadow: var(--shadow-cover);
  }
  .stack .cell {
    position: absolute;
    width: calc(var(--thumb) - 12px);
  }
  .stack .cell:nth-child(2) {
    top: 6px;
    left: 6px;
  }
  .stack .cell:nth-child(3) {
    top: 12px;
    left: 12px;
  }
  /* Two covers use the whole square too. */
  .stack .cell:nth-child(2):last-child {
    top: 12px;
    left: 12px;
  }
  .empty {
    display: grid;
    place-items: center;
    border: 1px dashed color-mix(in srgb, var(--text) 24%, transparent);
    border-radius: 6px;
    color: var(--text-muted);
  }
</style>
