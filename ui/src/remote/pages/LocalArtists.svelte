<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import Sentinel from "../components/Sentinel.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { localArtistTile } from "../convert";
  import { PagedItems } from "../paged.svelte";
  import { t } from "../i18n.svelte";

  /// The Local library's artists (album artists, as the desktop lists them), paged as it scrolls.
  const { api, actions } = useRemote();

  const artists = new PagedItems((offset, limit) =>
    api.libraryArtists({ include_track_artists: false, page: { offset, limit } }),
  );

  let loadingMore = $state(false);
  let failed = $state(false);
  const hasMore = $derived(artists.total > artists.items.length);

  async function loadMore() {
    if (loadingMore || !hasMore) return;
    loadingMore = true;
    failed = false;
    try {
      await artists.more();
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
    <h1>{t("library.localArtists")}</h1>
  </header>
  <Loader load={() => artists.first()} key="local-artists">
    {#snippet children()}
      {#if artists.items.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf tiles={artists.items.map(localArtistTile)} grid />
        {#if hasMore}
          {#if !failed}<Sentinel onvisible={loadMore} armed={artists.items.length} />{/if}
          <div class="tail">
            {#if failed}
              <button class="pill" onclick={loadMore}>{t("list.retry")}</button>
            {:else}
              <span class="muted" role="status">{t("list.loadingMore", { left: artists.total - artists.items.length })}</span>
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
