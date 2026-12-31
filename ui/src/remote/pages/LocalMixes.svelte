<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { localMixTile } from "../convert";
  import { t } from "../i18n.svelte";

  /// Local's mixes (V2-D15): one tile per shelf the PC lists, the mixes by sound after the
  /// others, each opening the mix.
  const { api, actions } = useRemote();

  async function load() {
    const [shelves, sound] = await Promise.all([
      api.localMixes(),
      // The page still lists the others when the mixes by sound cannot be read.
      api.localSoundMixes().then(
        (answer) => answer.shelves,
        () => [],
      ),
    ]);
    return [...shelves, ...sound];
  }
</script>

<div class="page">
  <header class="page-head">
    <button class="icon-btn" aria-label={t("common.back")} onclick={() => actions.back()}>
      <Icon name="chevron-left" size={22} />
    </button>
    <h1>{t("library.localMixes")}</h1>
  </header>
  <Loader {load} key="local-mixes">
    {#snippet children(mixes)}
      {#if mixes.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf tiles={mixes.map(localMixTile)} grid />
      {/if}
    {/snippet}
  </Loader>
</div>
