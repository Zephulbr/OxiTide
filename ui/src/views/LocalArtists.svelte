<script lang="ts">
  import { untrack } from "svelte";
  import { api, type ArtistSummary } from "../lib/api";
  import ArtistRecord from "../lib/components/ArtistRecord.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import { endReached } from "../lib/endReached";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, openLocalSetup } from "../lib/localLibrary";
  import type { Nav } from "../lib/nav.svelte";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav }: { nav: Nav } = $props();

  /// Off: album artists only. On: also the artists who appear only on tracks.
  let showAll = $state(false);

  const list = createPagedList<ArtistSummary>((offset, limit) =>
    api.libraryArtists(LOCAL_SOURCE, { include_track_artists: showAll, page: { offset, limit } }),
  );

  const local = $derived(sources.get(LOCAL_SOURCE));

  function restart() {
    list.reset();
    void list.loadMore();
  }

  function loadMoreIfIdle() {
    if (!list.loading && !list.done) void list.loadMore();
  }

  $effect(() => {
    untrack(restart);
  });

  // The tag editor saved files: artists may have been renamed, merged or split.
  $effect(() => tagEditor.onSaved(() => untrack(restart)));
</script>

<div class="artists">
  <header class="page-head">
    <div class="title-block">
      <h2>{t("route.artists")}</h2>
      <!-- Space held while loading (no "0 artists" flash, no header reflow), as on TIDAL's Artists. -->
      <span
        class="summary tnum"
        style:visibility={list.items.length === 0 || list.error !== "" ? "hidden" : undefined}
      >{t("local.artists.count", { count: list.total })}</span>
    </div>
    <button
      class="toggle"
      class:on={showAll}
      aria-pressed={showAll}
      onclick={() => {
        showAll = !showAll;
        restart();
      }}
    >{t("local.artists.showAll")}</button>
  </header>
  {#if list.items.length === 0 && list.loading}
    <Loading />
  {:else if list.items.length === 0 && list.error !== ""}
    <ErrorState message={libraryErrorMessage(list.error)} onRetry={restart} />
  {:else if list.items.length === 0 && list.done}
    <EmptyState
      message={t("local.empty")}
      action={local?.state === "needs_setup" ? { label: t("nav.local.setUp"), run: () => openLocalSetup(nav) } : undefined}
    />
  {:else}
    <!-- TIDAL's Artists cards (ArtistRecord): a round portrait, the name centred under it. -->
    <div class="grid pane arrive" role="list">
      {#each list.items as artist (artist.artist)}
        <div class="cell" role="listitem">
          <ArtistRecord
            picture={artist.art}
            name={artist.name}
            onclick={() => nav.goto({ name: "artist", id: artist.artist })}
          />
        </div>
      {/each}
    </div>
    {#if list.error !== ""}
      <ErrorState message={libraryErrorMessage(list.error)} onRetry={loadMoreIfIdle} />
    {:else if !list.done}
      <div class="sentinel" aria-hidden="true" use:endReached={{ key: list.items.length, onEnd: loadMoreIfIdle }}></div>
    {/if}
  {/if}
</div>

<style>
  .artists {
    container-type: inline-size;
    padding-inline: 24px;
  }
  /* The same column steps as the Local albums grid (a container query). */
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 8), minmax(0, 1fr));
    gap: 18px 14px;
  }
  @container (max-width: 1240px) {
    .grid { --cols: 7; }
  }
  @container (max-width: 1080px) {
    .grid { --cols: 6; }
  }
  @container (max-width: 920px) {
    .grid { --cols: 5; }
  }
  @container (max-width: 760px) {
    .grid { --cols: 4; }
  }
  @container (max-width: 600px) {
    .grid { --cols: 3; }
  }
  @container (max-width: 440px) {
    .grid { --cols: 2; }
  }
  .cell {
    min-width: 0;
  }
  .title-block {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .title-block h2 {
    margin: 0;
  }
  .summary {
    color: color-mix(in srgb, var(--text) 62%, transparent);
    font-size: 14px;
  }
  .toggle {
    padding: 6px 14px;
    border: 1px solid var(--line);
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .toggle:hover {
    color: var(--text);
    background: var(--surface-2);
  }
  .toggle.on {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  @media (forced-colors: active) {
    .toggle.on {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  .sentinel {
    height: 1px;
  }
</style>
