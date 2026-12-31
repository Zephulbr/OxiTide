<script lang="ts" generics="T">
  import { untrack } from "svelte";
  import type { Page, Paged } from "../../lib/api";
  import { useRemote } from "../context";
  import type { Tile } from "../convert";
  import { t } from "../i18n.svelte";
  import { PagedItems } from "../paged.svelte";
  import Loader from "./Loader.svelte";
  import Sentinel from "./Sentinel.svelte";
  import Shelf from "./Shelf.svelte";

  /// A grid of the Local library, read page by page as it scrolls. Another `key` is another list.
  let { key, load, tile }: { key: string; load: (page: Page) => Promise<Paged<T>>; tile: (item: T) => Tile } = $props();
  const { actions } = useRemote();

  let list = $state.raw<PagedItems<T> | null>(null);
  let loadingMore = $state(false);
  let failed = $state(false);
  const left = $derived(list ? list.total - list.items.length : 0);

  function open() {
    failed = false;
    const ask = untrack(() => load);
    return new PagedItems<T>((offset, limit) => ask({ offset, limit })).first();
  }

  async function loadMore() {
    if (!list || loadingMore || left <= 0) return;
    loadingMore = true;
    failed = false;
    try {
      await list.more();
    } catch (e) {
      failed = true;
      actions.fail(e);
    } finally {
      loadingMore = false;
    }
  }
</script>

<Loader load={open} {key} bind:value={list}>
  {#snippet children(list)}
    {#if list.items.length === 0}
      <p class="muted">{t("common.empty")}</p>
    {:else}
      <Shelf tiles={list.items.map(tile)} grid />
      {#if left > 0}
        {#if !failed}<Sentinel onvisible={loadMore} armed={list.items.length} />{/if}
        <div class="tail">
          {#if failed}
            <button class="pill" onclick={loadMore}>{t("list.retry")}</button>
          {:else}
            <span class="muted" role="status">{t("list.loadingMore", { left })}</span>
          {/if}
        </div>
      {/if}
    {/if}
  {/snippet}
</Loader>

<style>
  .tail {
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 56px;
    font-size: 13px;
  }
</style>
