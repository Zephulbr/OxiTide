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
  import { findOrClosest } from "../lib/closestQuery";
  import Corrected from "../lib/components/Corrected.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import GenreTagFilter from "../lib/components/GenreTagFilter.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import { searchNeedle } from "../lib/searchText";
  import { endReached } from "../lib/endReached";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, memoizedBy, openLocalSetup } from "../lib/localLibrary";
  import { genreListRoute, type Nav } from "../lib/nav.svelte";
  import { sortMemory } from "../lib/sortMemory.svelte";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { joinNames } from "../lib/tagHealthIssues";
  import type { Toasts } from "../lib/toasts.svelte";
  import { t } from "../lib/i18n.svelte";

  let {
    genres = [],
    nav,
    toasts,
  }: {
    /// The route's genres, none for every artist: the tags of the page's filter are written into it.
    genres?: string[];
    nav: Nav;
    toasts: Toasts;
  } = $props();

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
    api.libraryArtists(LOCAL_SOURCE, {
      include_track_artists: showAll,
      sort: libraryOrder,
      genres: genres.length === 0 ? undefined : [...genres],
      page: { offset, limit },
    }),
  );

  const local = $derived(sources.get(LOCAL_SOURCE));

  /// TIDAL's Artists filter and orders, over the loaded artists. The name index needs every
  /// artist (its sections and the jump's counts; "The …" files under the next word, so it
  /// can come from any page) and so does a filter, so the rest load first, as on the
  /// Tracks page. Date added pages in as the list scrolls.
  let query = $state("");
  const needAll = $derived(sortMode !== "date" || searchNeedle(query) !== "");
  const matching = (text: string) => visibleArtists(list.items, text, sortMode);
  /// A mistyped name is only taken for another one once every artist is there to be it.
  const found = $derived(
    list.done
      ? findOrClosest(query, matching, () => list.items.map((artist) => artist.name))
      : { rows: matching(query), corrected: null },
  );
  const shown = $derived(found.rows);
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

  // Other genres are another list; the page stays (its key is the route's name).
  const wanted = $derived(JSON.stringify(genres));
  $effect(() => {
    void wanted;
    untrack(restart);
  });

  // The tag editor saved files: artists may have been renamed, merged or split, and genres changed.
  let saves = $state(0);
  $effect(() =>
    tagEditor.onSaved(() => {
      saves += 1;
      untrack(() => {
        clearSpotlights();
        restart();
      });
    }),
  );

  // Pictures were looked up or forgotten (V2-D44).
  $effect(() => {
    const following = follow(LOCAL_ART_CHANGED_EVENT, restart);
    return () => following.stop();
  });
</script>

<div class="artists">
  <header class="page-head with-lip">
    <div class="title-block">
      <h2>{t("route.artists")}</h2>
      <!-- Space held while loading (no "0 artists" flash, no header reflow), as on TIDAL's Artists. -->
      <span
        class="summary tnum"
        style:visibility={list.items.length === 0 || list.error !== "" ? "hidden" : undefined}
      >{t("local.artists.count", { count: list.total })}</span>
    </div>
    <GenreTagFilter
      value={query}
      onText={(text) => (query = text)}
      tags={genres}
      onTags={(next) => nav.replace(genreListRoute("local-artists", next))}
      load={(within) => api.libraryGenres(LOCAL_SOURCE, within)}
      revision={saves}
      count={(genre) => (showAll ? genre.all_artists : genre.artists) ?? 0}
      placeholder={t("profiles.search")}
    />
    <div class="side">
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
    </div>
  </header>
  {#if list.items.length === 0 && list.loading}
    <Loading />
  {:else if list.items.length === 0 && list.error !== ""}
    <ErrorState message={libraryErrorMessage(list.error)} onRetry={restart} />
  {:else if list.items.length === 0 && list.done && genres.length === 0}
    <EmptyState
      message={t("local.empty")}
      action={local?.state === "needs_setup" ? { label: t("nav.local.setUp"), run: () => openLocalSetup(nav) } : undefined}
    />
  {:else if shown.length === 0 && needAll && !list.done && list.error === ""}
    <Loading />
  {:else if shown.length === 0 && list.error === ""}
    <p class="muted no-match">{t("profiles.noMatch", { query: joinNames([...genres, query.trim()].filter(Boolean)) })}</p>
  {:else}
    {#if found.corrected !== null}<Corrected query={found.corrected} />{/if}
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
