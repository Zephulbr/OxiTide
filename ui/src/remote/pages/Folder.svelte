<script lang="ts">
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { collectionTile } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";

  /// A folder of playlists, read-only (spec §2: no management from the phone). Its own answer has no name, so the
  /// tapped tile's stands over it.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const { api } = useRemote();
</script>

<div class="page">
  <PageHead title={seed?.title || t("library.playlists")} />
  <Loader load={async () => (await api.getCollectionItems(id)).map(collectionTile)} key={id}>
    {#snippet children(tiles)}
      {#if tiles.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <TileGrid {tiles} label={t("filter.playlists")} subtitle={false} />
      {/if}
    {/snippet}
  </Loader>
</div>
