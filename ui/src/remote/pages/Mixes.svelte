<script lang="ts">
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { mixTile } from "../convert";
  import { t } from "../i18n.svelte";
  import { localMixTiles } from "../local";
  import type { Source } from "../sources.svelte";

  /// The mixes you saved on TIDAL, or those the PC makes from its own files (V2-D15).
  let { of }: { of: Source } = $props();
  const { api } = useRemote();

  const load = async () => (of === "tidal" ? (await api.getFavoriteMixes()).map(mixTile) : localMixTiles(api));
</script>

<div class="page">
  <PageHead title={t(of === "tidal" ? "library.mixes" : "library.localMixes")} />
  <Loader {load} key={of}>
    {#snippet children(tiles)}
      {#if tiles.length === 0}
        <p class="muted">{t(of === "tidal" ? "mixes.empty" : "common.empty")}</p>
      {:else}
        <TileGrid {tiles} label={t("filter.mixes")} />
      {/if}
    {/snippet}
  </Loader>
</div>
