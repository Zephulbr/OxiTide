<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import Sections from "../components/Sections.svelte";
  import Shelf from "../components/Shelf.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { mixTile, type Tile } from "../convert";
  import { t } from "../i18n.svelte";
  import { localMixTiles } from "../local";
  import type { HomeFeed } from "../routes";
  import { TileList } from "../tileList.svelte";

  /// Home, with its three lists (RM2-D23). Which one is chosen is part of the address, but no step of Back. Without
  /// TIDAL there are none, and Home shows the mixes the PC makes from its own files.
  let { source }: { source: HomeFeed } = $props();
  const { api, actions, keys, sources, store } = useRemote();
  const live = $derived(store.phase === "live");

  const LISTS = [
    { id: "home", label: "tab.home" },
    { id: "foryou", label: "feed.forYou" },
    { id: "mixes", label: "library.mixes" },
  ] as const;

  let mixes = $state.raw<Tile[] | null>(null);
  const list = new TileList(() => mixes ?? [], () => t("filter.mixes"));
  const find = $derived(source === "mixes" && sources.tidal ? list : null);
  onMount(() =>
    keys.tab("home", {
      get title() {
        return t("tab.home");
      },
      get find() {
        return find;
      },
    }),
  );
</script>

<div class="page" class:keyed={find?.long}>
  <header>
    <span class="sign"><Icon name="monitor" size={22} /></span>
    <div>
      <h1>OxiTide</h1>
      <p class="muted"><i class:live></i>{live ? t("home.connected") : t("connect.reconnecting")}</p>
    </div>
    <button class="icon-btn" aria-label={t("settings.title")} onclick={() => actions.openSettings()}>
      <Icon name="settings" size={22} />
    </button>
  </header>

  {#if !sources.tidal}
    <Loader load={() => localMixTiles(api)}>
      {#snippet children(tiles)}
        {#if tiles.length === 0}
          <p class="muted">{t("common.empty")}</p>
        {:else}
          <Shelf title={t("explore.localMixes")} {tiles} grid />
        {/if}
      {/snippet}
    </Loader>
  {:else}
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
      <Loader load={async () => (await api.getFavoriteMixes()).map(mixTile)} bind:value={mixes}>
        {#snippet children(tiles)}
          {#if tiles.length === 0}
            <p class="muted">{t("mixes.empty")}</p>
          {:else}
            <TileGrid {list} />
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
  {/if}
</div>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 44px;
    margin-bottom: 6px;
  }
  header div {
    flex: 1;
    min-width: 0;
  }
  .sign {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    color: var(--accent);
  }
  h1 {
    font-size: 16px;
    letter-spacing: -0.01em;
    line-height: 1.25;
  }
  p {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.2;
  }
  i {
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 6px;
    border-radius: 50%;
    vertical-align: 1px;
    background: var(--warning);
  }
  i.live {
    background: var(--success);
  }
  header .icon-btn {
    margin-right: -8px;
  }
</style>
