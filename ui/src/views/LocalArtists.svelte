<script lang="ts">
  import { untrack } from "svelte";
  import { api, LOCAL_ART_CHANGED_EVENT, type ArtistSummary } from "../lib/api";
  import { groupArtists, visibleArtists, type ArtistSort } from "../lib/artistSort";
  import ArtistLetterGrid from "../lib/components/ArtistLetterGrid.svelte";
  import ArtistRecord from "../lib/components/ArtistRecord.svelte";
  import { follow } from "../lib/follow";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import { searchNeedle } from "../lib/searchText";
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

  /// TIDAL's Artists filter and name orders, over the loaded artists (the library pages them A
  /// to Z): a filter or Z to A needs every artist, so the rest load first, as on the Tracks page.
  let query = $state("");
  let sortMode = $state<Extract<ArtistSort, "name" | "name-desc">>("name");
  const needAll = $derived(searchNeedle(query) !== "" || sortMode === "name-desc");
  const shown = $derived(visibleArtists(list.items, query, sortMode));
  /// Name order reads as crates, one divider per letter (TIDAL's name order).
  const groups = $derived(groupArtists(shown));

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

  function loadMoreIfIdle() {
    if (!list.loading && !list.done) void list.loadMore();
  }

  $effect(() => {
    untrack(restart);
  });

  // The tag editor saved files: artists may have been renamed, merged or split.
  $effect(() => tagEditor.onSaved(() => untrack(restart)));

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
        { value: "name", label: t("sort.option.nameAz") },
        { value: "name-desc", label: t("sort.option.nameZa") },
      ]}
      label={t("profiles.sortLabel")}
      onchange={(value) => (sortMode = value as "name" | "name-desc")}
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
    <!-- TIDAL's Artists page: one flowing grid in name order, a letter tag on each letter's
         first artist (ArtistLetterGrid; ArtistRecord: a round portrait, the name under it). -->
    {#snippet record(artist: ArtistSummary)}
      <ArtistRecord
        picture={artist.art}
        covers={artist.covers}
        name={artist.name}
        onclick={() => nav.goto({ name: "artist", id: artist.artist })}
      />
    {/snippet}
    <ArtistLetterGrid {groups} key={(artist) => artist.artist} cell={record} arrive />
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
