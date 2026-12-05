<script lang="ts">
  import { untrack } from "svelte";
  import {
    api,
    LOCAL_ART_CHANGED_EVENT,
    type AlbumSort,
    type AlbumSummary,
    type SortDirection,
  } from "../lib/api";
  import { follow } from "../lib/follow";
  import { albumCardFromSummary } from "../lib/cardRows";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import { endReached } from "../lib/endReached";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, memoizedBy, openLocalSetup } from "../lib/localLibrary";
  import type { Nav } from "../lib/nav.svelte";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav }: { nav: Nav } = $props();

  let sort = $state<AlbumSort>("artist");
  /// "" is no genre filter.
  let genre = $state("");
  let genres = $state<string[]>([]);

  /// Names and years read A to Z; recently added reads newest first.
  function directionOf(order: AlbumSort): SortDirection {
    return order === "recently_added" ? "descending" : "ascending";
  }

  const list = createPagedList<AlbumSummary>((offset, limit) =>
    api.libraryAlbums(LOCAL_SOURCE, {
      sort,
      direction: directionOf(sort),
      genre: genre === "" ? undefined : genre,
      page: { offset, limit },
    }),
  );

  const cardOf = memoizedBy(albumCardFromSummary);
  const cards = $derived(list.items.map(cardOf));
  const local = $derived(sources.get(LOCAL_SOURCE));

  /// A new sort or genre is a new list: it starts again from its first page.
  function restart() {
    list.reset();
    void list.loadMore();
  }

  function loadMoreIfIdle() {
    if (!list.loading && !list.done) void list.loadMore();
  }

  $effect(() => {
    untrack(() => {
      api.libraryGenres(LOCAL_SOURCE).then(
        (names) => (genres = names),
        () => {},
      );
      restart();
    });
  });

  // The tag editor saved files: albums may have been renamed, merged or split.
  $effect(() => tagEditor.onSaved(() => untrack(restart)));

  // Covers were looked up or forgotten (V2-D44).
  $effect(() => {
    const following = follow(LOCAL_ART_CHANGED_EVENT, restart);
    return () => following.stop();
  });
</script>

<div class="albums">
  <header class="page-head">
    <div class="title-block">
      <h2>{t("route.albums")}</h2>
      {#if !list.loading && list.error === "" && list.items.length > 0}
        <span class="summary tnum">{t("albums.count", { count: list.total })}</span>
      {/if}
    </div>
    <div class="tools">
      {#if genres.length > 0}
        <SortSelect
          value={genre}
          options={[
            { value: "", label: t("local.albums.allGenres") },
            ...genres.map((name) => ({ value: name, label: name })),
          ]}
          label={t("local.albums.genreLabel")}
          onchange={(value) => {
            genre = value;
            restart();
          }}
        />
      {/if}
      <SortSelect
        value={sort}
        options={[
          { value: "artist", label: t("sort.option.artistAz") },
          { value: "title", label: t("sort.option.titleAz") },
          { value: "year", label: t("local.albums.sortYear") },
          { value: "recently_added", label: t("sort.option.recentlyAdded") },
        ]}
        label={t("albums.sortLabel")}
        onchange={(value) => {
          sort = value as AlbumSort;
          restart();
        }}
      />
    </div>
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
    <div class="grid pane" role="list">
      {#each cards as card (card.id)}
        <div class="cell" role="listitem">
          <MediaCard {card} variant="tile" onclick={() => { if (card.route) nav.goto(card.route); }} />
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
  /* A wider inset than the shared page gutter at the sides, so the shelf
     sits off the sidebar and the window edge. */
  .albums {
    container-type: inline-size;
    padding-inline: 24px;
  }
  /* Eight across a wide window, stepping down as the column narrows so a
     tile never drops much below ~140px. A container query, not a JS count:
     the queue dock's glide measures layout synchronously (AGENTS.md). */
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
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .summary {
    color: color-mix(in srgb, var(--text) 62%, transparent);
    font-size: 14px;
  }
  .sentinel {
    height: 1px;
  }
  /* Playlists' card padding and caption type: at this cover size the
     shared tile's caption reads too small. */
  .grid :global(.media.tile) {
    padding: 10px;
  }
  .grid :global(.media .title) {
    font-size: 15px;
    font-weight: 600;
  }
  .grid :global(.media .sub) {
    font-size: 13px;
  }
</style>
