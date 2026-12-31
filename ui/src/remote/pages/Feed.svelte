<script lang="ts">
  import Loader from "../components/Loader.svelte";
  import Sections from "../components/Sections.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { mixTile } from "../convert";
  import { t } from "../i18n.svelte";
  import type { HomeFeed } from "../routes";

  /// Home, with its three lists (RM2-D23). Which one is chosen is part of the address, but no step of Back.
  let { source }: { source: HomeFeed } = $props();
  const { api } = useRemote();

  const LISTS = [
    { id: "home", label: "tab.home" },
    { id: "foryou", label: "feed.forYou" },
    { id: "mixes", label: "library.mixes" },
  ] as const;
</script>

<div class="page">
  <nav class="chips" aria-label={t("feed.browse")}>
    {#each LISTS as list (list.id)}
      <a
        class="key"
        href={`#/${list.id}`}
        class:primary={list.id === source}
        aria-current={list.id === source ? "page" : undefined}
      >
        {t(list.label)}
      </a>
    {/each}
  </nav>
  {#if source === "mixes"}
    <Loader load={api.getFavoriteMixes}>
      {#snippet children(mixes)}
        {#if mixes.length === 0}
          <p class="muted">{t("mixes.empty")}</p>
        {:else}
          <TileGrid tiles={mixes.map(mixTile)} label={t("filter.mixes")} />
        {/if}
      {/snippet}
    </Loader>
  {:else}
    <Loader load={() => (source === "home" ? api.getHome() : api.getForYou())} key={source}>
      {#snippet children(sections)}
        <Sections {sections} />
      {/snippet}
    </Loader>
  {/if}
</div>
