<script lang="ts">
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { collectionTile, type Tile } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { TileList } from "../tileList.svelte";

  /// A folder of playlists, read-only (spec §2: no management from the phone). Its own answer has no name, so the
  /// tapped tile's stands over it.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const { api } = useRemote();

  let found = $state.raw<Tile[] | null>(null);
  const list = new TileList(() => found ?? [], () => t("filter.playlists"), () => false);
</script>

<div class="page">
  <PageHead title={seed?.title || t("library.playlists")} find={list} />
  <Loader load={async () => (await api.getCollectionItems(id)).map(collectionTile)} key={id} bind:value={found}>
    {#snippet children(tiles)}
      {#if tiles.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <TileGrid {list} />
      {/if}
    {/snippet}
  </Loader>
</div>
