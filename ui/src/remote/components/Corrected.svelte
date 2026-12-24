<script lang="ts">
  import { tSplit } from "../i18n.svelte";

  /// Says what a filtered list shows when it is not what was typed (the desktop's `Corrected`).
  let { query }: { query: string } = $props();

  const [before, after] = $derived(tSplit("filter.corrected", "query"));
</script>

<p class="muted" role="status">{before}<strong>{query}</strong>{after}</p>

<style>
  strong {
    color: var(--text);
    font-weight: 600;
  }
</style>
