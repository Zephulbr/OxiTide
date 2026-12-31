<script lang="ts">
  import { untrack } from "svelte";
  import { t } from "../i18n.svelte";
  import { showStart } from "../listStart";
  import type { SongList } from "../songList.svelte";
  import Corrected from "./Corrected.svelte";
  import Sentinel from "./Sentinel.svelte";
  import TrackRow from "./TrackRow.svelte";

  /// A page's songs; the keys for all of them are at the bottom (`KeyBar`). `numbered` shows album track numbers. A
  /// list that is read page by page loads the next one as its end scrolls into view. The search among the keys (title
  /// or artist) loads the whole list, so it covers every track; Play, Shuffle and *Add all* then work on the matches.
  let { list, numbered = false }: { list: SongList; numbered?: boolean } = $props();

  let start = $state<HTMLElement | null>(null);
  $effect(() => {
    if (list.query) untrack(() => showStart(start));
  });

  /// Each row's place in the whole list: a stable key while the filter changes, so kept rows are not rebuilt (and do
  /// not replay their rise-in).
  const place = $derived(new Map(list.rows.map((row, i) => [row, i])));

  $effect(() => {
    if (list.filtered) untrack(() => void list.fillForFilter());
  });
</script>

<i bind:this={start}></i>
{#if list.found.corrected !== null}<Corrected query={list.found.corrected} />{/if}

{#each list.shown as row, i (`${row.trackId}-${place.get(row)}`)}
  <TrackRow track={row} index={i} number={numbered ? (place.get(row) ?? i) + 1 : null} onplay={() => list.playRow(row)} />
{/each}

{#if list.filtered}
  {#if list.filling}
    <div class="tail">
      <span class="spinner" aria-hidden="true"></span>
      <span class="muted" role="status">{t("filter.loadingAll")}</span>
    </div>
  {:else if list.failed && list.hasMore}
    <div class="tail"><button class="pill" onclick={() => list.fillForFilter()}>{t("list.retry")}</button></div>
  {:else if list.shown.length === 0}
    <p class="muted">{t("filter.noMatch", { filter: list.query.trim() })}</p>
  {/if}
{:else if list.hasMore}
  <!-- Armed on `left`, which moves every page: a page of unavailable tracks adds no rows. -->
  {#if !list.failed}<Sentinel onvisible={() => list.loadMore()} armed={list.paging!.left} />{/if}
  <div class="tail">
    {#if list.failed}
      <button class="pill" onclick={() => list.loadMore()}>{t("list.retry")}</button>
    {:else}
      <span class="spinner" aria-hidden="true"></span>
      <span class="muted" role="status">{t("list.loadingMore", { left: list.paging!.left })}</span>
    {/if}
  </div>
{/if}

<style>
  i {
    display: block;
  }
  .tail {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    min-height: 56px;
    font-size: 13px;
  }
  .spinner {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid var(--surface-3);
    border-top-color: var(--accent);
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
