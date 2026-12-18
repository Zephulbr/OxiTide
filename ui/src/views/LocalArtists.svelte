<script lang="ts">
  import { untrack } from "svelte";
  import { api, LOCAL_ART_CHANGED_EVENT, type ArtistSummary } from "../lib/api";
  import type { IndexArtist } from "../lib/artistIndex";
  import { groupArtists, visibleArtists, type ArtistSort } from "../lib/artistSort";
  import { clearSpotlights } from "../lib/artistSpotlight";
  import ArtistGrid from "../lib/components/ArtistGrid.svelte";
  import ArtistIndex from "../lib/components/ArtistIndex.svelte";
  import ArtistRecord from "../lib/components/ArtistRecord.svelte";
  import { follow } from "../lib/follow";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import { searchNeedle } from "../lib/searchText";
  import { endReached } from "../lib/endReached";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, memoizedBy, openLocalSetup } from "../lib/localLibrary";
  import type { Nav } from "../lib/nav.svelte";
  import { sortMemory } from "../lib/sortMemory.svelte";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  /// Off: album artists only. On: also the artists who appear only on tracks.
  let showAll = $state(false);

  /// Name A–Z (the default), Z–A, or Date added: newest first by the day an artist's
  /// first track arrived. Remembered like a track list's sort (Settings, "Remember sorting").
  const SORT_KEY = "artists:local";
  const SORTS: readonly ArtistSort[] = ["date", "name", "name-desc"];
  const remembered = sortMemory()?.choice(SORT_KEY);
  let sortMode = $state<ArtistSort>(SORTS.includes(remembered as ArtistSort) ? (remembered as ArtistSort) : "name");
  /// The library's own order: by name (the page sorts the names itself), or by date.
  const libraryOrder = $derived(sortMode === "date" ? "recently_added" : "name");

  const list = createPagedList<ArtistSummary>((offset, limit) =>
    api.libraryArtists(LOCAL_SOURCE, { include_track_artists: showAll, sort: libraryOrder, page: { offset, limit } }),
  );

  const local = $derived(sources.get(LOCAL_SOURCE));

  /// TIDAL's Artists filter and orders, over the loaded artists. The name index needs every
  /// artist (its sections and the jump's counts; "The …" files under the next word, so it
  /// can come from any page) and so does a filter, so the rest load first, as on the
  /// Tracks page. Date added pages in as the list scrolls.
  let query = $state("");
  const needAll = $derived(sortMode !== "date" || searchNeedle(query) !== "");
  const shown = $derived(visibleArtists(list.items, query, sortMode));
  const indexOf = memoizedBy(
    (artist: ArtistSummary): IndexArtist => ({
      key: artist.artist,
      ref: artist.artist,
      name: artist.name,
      picture: artist.art,
      covers: artist.covers ?? [],
    }),
  );
  /// Name order reads as an index, one section per letter.
  const groups = $derived(sortMode === "date" ? null : groupArtists(shown.map(indexOf)));

  function loadAllIfNeeded() {
    if (needAll) void list.ensureAll();
  }

  $effect(() => {
    if (needAll) untrack(loadAllIfNeeded);
  });

  function restart() {
    list.reset();
    void list.loadMore();
    loadAllIfNeeded();
  }

  function setSort(value: ArtistSort) {
    const before = libraryOrder;
    sortMode = value;
    sortMemory()?.setChoice(SORT_KEY, value);
    if (libraryOrder !== before) restart();
  }

  function loadMoreIfIdle() {
    if (!list.loading && !list.done) void list.loadMore();
  }

  $effect(() => {
    untrack(restart);
  });

  // The tag editor saved files: artists may have been renamed, merged or split.
  $effect(() =>
    tagEditor.onSaved(() =>
      untrack(() => {
        clearSpotlights();
        restart();
      }),
    ),
  );

  // Pictures were looked up or forgotten (V2-D44).
  $effect(() => {
    const following = follow(LOCAL_ART_CHANGED_EVENT, restart);
    return () => following.stop();
  });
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
    <input
      class="search-input page-filter"
      placeholder={t("profiles.search")}
      value={query}
      oninput={(event) => (query = event.currentTarget.value)}
      aria-label={t("profiles.search")}
    />
    <SortSelect
      value={sortMode}
      options={[
        { value: "date", label: t("table.column.added") },
        { value: "name", label: t("sort.option.nameAz") },
        { value: "name-desc", label: t("sort.option.nameZa") },
      ]}
      label={t("profiles.sortLabel")}
      onchange={(value) => setSort(value as ArtistSort)}
    />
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
  {:else if shown.length === 0 && needAll && !list.done && list.error === ""}
    <Loading />
  {:else if shown.length === 0 && list.error === ""}
    <p class="muted no-match">{t("profiles.noMatch", { query: query.trim() })}</p>
  {:else}
    {#if groups}
      <!-- Name order: the index and its panel (ArtistIndex, shared with TIDAL's Artists). -->
      <ArtistIndex
        {groups}
        {toasts}
        onOpen={(artist) => {
          if (artist.ref) nav.goto({ name: "artist", id: artist.ref });
        }}
        onOpenRoute={(route) => nav.goto(route)}
        arrive
      />
    {:else}
      <!-- Date added: the round portraits in one plain grid (ArtistRecord), as on TIDAL's Artists. -->
      <ArtistGrid arrive>
        {#each shown as artist (artist.artist)}
          <ArtistRecord
            picture={artist.art}
            covers={artist.covers}
            name={artist.name}
            onclick={() => nav.goto({ name: "artist", id: artist.artist })}
          />
        {/each}
      </ArtistGrid>
    {/if}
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
    padding-bottom: 32px;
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
