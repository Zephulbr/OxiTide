<script lang="ts">
  import { api, type PageItem } from "../lib/api";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import { cardRowFromPageItem } from "../lib/cardRows";
  import { isSingle } from "../lib/media";
  import type { Nav } from "../lib/nav.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav }: { nav: Nav } = $props();

  let items = $state<PageItem[]>([]);
  /// The purchases as cards, converted once when the list arrives. A card
  /// without a subtitle shows its type (a single's card already names it).
  const cards = $derived(
    items.map((item) =>
      cardRowFromPageItem(item.subtitle || isSingle(item) ? item : { ...item, subtitle: item.item_type }),
    ),
  );
  let loading = $state(true);
  let error = $state("");

  async function load() {
    loading = true;
    error = "";
    try {
      items = await api.getPurchases();
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void load();
  });
</script>

<h2>{t("route.purchases")}</h2>
{#if loading}
  <Loading />
{:else if error}
  <ErrorState message={error} onRetry={load} />
{:else if items.length === 0}
  <EmptyState message={t("purchases.empty")} />
{:else}
  <div class="purchases">
    {#each items as item, i (item.id || item.title)}
      {@const route = cards[i].route}
      <MediaCard
        card={cards[i]}
        variant="row"
        onclick={route ? () => nav.goto(route) : undefined}
      />
    {/each}
  </div>
{/if}

<style>
  .purchases {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(380px, 1fr));
    gap: 8px 20px;
  }
</style>
