<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { localMixTile } from "../convert";
  import { t } from "../i18n.svelte";

  /// Local's mixes (V2-D15): one tile per shelf the PC lists, each opening the mix.
  const { api } = useRemote();
</script>

<div class="page">
  <header class="page-head">
    <button class="icon-btn" aria-label={t("common.back")} onclick={() => history.back()}>
      <Icon name="chevron-left" size={22} />
    </button>
    <h1>{t("library.localMixes")}</h1>
  </header>
  <Loader load={() => api.localMixes()} key="local-mixes">
    {#snippet children(mixes)}
      {#if mixes.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf tiles={mixes.map(localMixTile)} grid />
      {/if}
    {/snippet}
  </Loader>
</div>
