<script lang="ts">
  import { untrack } from "svelte";
  import { showStart } from "../listStart";
  import type { TileList } from "../tileList.svelte";
  import { t } from "../i18n.svelte";
  import Corrected from "./Corrected.svelte";
  import Shelf from "./Shelf.svelte";

  /// A grid that comes whole (playlists, albums, artists, mixes). The search for it is among the page's keys.
  let { list }: { list: TileList } = $props();

  let start = $state<HTMLElement | null>(null);
  $effect(() => {
    if (list.query) untrack(() => showStart(start));
  });
</script>

<div bind:this={start}>
  {#if list.query.trim() && list.found.rows.length === 0}
    <p class="muted">{t("filter.noItems", { filter: list.query.trim() })}</p>
  {/if}
  {#if list.found.corrected !== null}<Corrected query={list.found.corrected} />{/if}
  <Shelf tiles={list.found.rows} grid />
</div>