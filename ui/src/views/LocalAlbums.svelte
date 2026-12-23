<script lang="ts">
  import { untrack } from "svelte";
  import {
    api,
    LOCAL_ART_CHANGED_EVENT,
    type AlbumSort,
    type AlbumSummary,
    type GenreHit,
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
  import { formsMatch, searchForms, searchNeedle } from "../lib/searchText";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav }: { nav: Nav } = $props();

  let sort = $state<AlbumSort>("artist");
  /// "" is no genre filter.
  let genre = $state("");
  let genres = $state.raw<GenreHit[]>([]);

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

  /// TIDAL's Albums filter: the title or any credited artist, folded as `lib/searchText.ts`
  /// folds it. It needs every album, so the rest load first, as on the Tracks page.
  let query = $state("");
  const needle = $derived(searchNeedle(query));
  const formsOf = memoizedBy((album: AlbumSummary) =>
    [album.title, album.artist, ...(album.artists ?? []).map((artist) => artist.name)].flatMap(searchForms),
  );
  const shown = $derived(
    needle === "" ? list.items : list.items.filter((album) => formsMatch(formsOf(album), needle)),
  );

  const cardOf = memoizedBy(albumCardFromSummary);
  const cards = $derived(shown.map(cardOf));
  const local = $derived(sources.get(LOCAL_SOURCE));

  function loadAllIfNeeded() {
    if (needle !== "") void list.ensureAll();
  }

  $effect(() => {
    if (needle !== "") untrack(loadAllIfNeeded);
  });

  /// A new sort or genre is a new list: it starts again from its first page.
  function restart() {
    list.reset();
    void list.loadMore();
    loadAllIfNeeded();
  }

  function loadMoreIfIdle() {
    if (!list.loading && !list.done) void list.loadMore();
  }

  $effect(() => {
    untrack(() => {
      api.libraryGenres(LOCAL_SOURCE).then(
        (hits) => (genres = hits),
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
      <!-- Space held while loading (no "0 albums" flash, no header reflow), as on TIDAL's Artists. -->
      <span
        class="summary tnum"
        style:visibility={list.items.length === 0 || list.error !== "" ? "hidden" : undefined}
      >{t("albums.count", { count: list.total })}</span>
    </div>
    <input
      class="search-input page-filter"
      placeholder={t("albums.search")}
      value={query}
      oninput={(event) => (query = event.currentTarget.value)}
      aria-label={t("albums.search")}
    />
    <div class="tools">
      {#if genres.length > 0}
        <SortSelect
          value={genre}
          options={[
            { value: "", label: t("local.albums.allGenres") },
            ...genres.map(({ name, albums }) => ({ value: name, label: name, note: String(albums) })),
          ]}
          search={{ placeholder: t("filter.findGenre"), none: t("filter.noGenre") }}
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
  {:else if shown.length === 0 && !list.done && list.error === ""}
    <Loading />
  {:else if shown.length === 0 && list.error === ""}
    <p class="muted no-match">{t("albums.noMatch", { query: query.trim() })}</p>
  {:else}
    <div class="grid pane arrive" role="list">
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
  .no-match {
    margin-top: 48px;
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
