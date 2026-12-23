<script lang="ts">
  import { tSplit } from "../i18n.svelte";

  /// Says what a list or a search shows results for when it is not what was typed: the spelling
  /// `lib/closestQuery.ts`, the library or TIDAL found close to it.
  let { query, center = false }: { query: string; center?: boolean } = $props();

  const [before, after] = $derived(tSplit("search.corrected", "query"));
</script>

<p class="corrected" class:center role="status">{before}<strong>{query}</strong>{after}</p>

<style>
  .corrected {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 13px;
  }
  /* Under a centred search (Explore), which spaces its own rows. */
  .center {
    margin: 0;
    text-align: center;
  }
  strong {
    color: var(--text);
    font-weight: 600;
  }
</style>
