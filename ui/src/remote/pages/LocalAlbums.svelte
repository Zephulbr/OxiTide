<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import Sentinel from "../components/Sentinel.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { localAlbumTile } from "../convert";
  import { PagedItems } from "../paged.svelte";
  import { t } from "../i18n.svelte";

  /// The Local library's albums: a grid of covers, paged as it scrolls.
  const { api, actions } = useRemote();

  const albums = new PagedItems((offset, limit) =>
    api.libraryAlbums({
      sort: "artist",
      direction: "ascending",
      page: { offset, limit },
    }),
  );

  let loadingMore = $state(false);
  let failed = $state(false);
  const hasMore = $derived(albums.total > albums.items.length);

  async function loadMore() {
    if (loadingMore || !hasMore) return;
    loadingMore = true;
    failed = false;
    try {
      await albums.more();
    } catch (e) {
      failed = true;
      actions.fail(e);
    } finally {
      loadingMore = false;
    }
  }
</script>

<div class="page">
  <header class="page-head">
    <button class="icon-btn" aria-label={t("common.back")} onclick={() => history.back()}>
      <Icon name="chevron-left" size={22} />
    </button>
    <h1>{t("library.localAlbums")}</h1>
  </header>
  <Loader load={() => albums.first()} key="local-albums">
    {#snippet children()}
      {#if albums.items.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf tiles={albums.items.map(localAlbumTile)} grid />
        {#if hasMore}
          {#if !failed}<Sentinel onvisible={loadMore} armed={albums.items.length} />{/if}
          <div class="tail">
            {#if failed}
              <button class="pill" onclick={loadMore}>{t("list.retry")}</button>
            {:else}
              <span class="muted" role="status">{t("list.loadingMore", { left: albums.total - albums.items.length })}</span>
            {/if}
          </div>
        {/if}
      {/if}
    {/snippet}
  </Loader>
</div>

<style>
  .tail {
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 56px;
    font-size: 13px;
  }
</style>
