<script lang="ts">
  import { untrack } from "svelte";
  import type { Artist } from "../lib/api";
  import { load as loadCached, peek } from "../lib/viewCache";
  import { favoriteArtistsSource, myProfileSource } from "../lib/viewData";
  import type { IndexArtist } from "../lib/artistIndex";
  import { groupArtists, visibleArtists, type ArtistSort } from "../lib/artistSort";
  import { memoizedBy } from "../lib/localLibrary";
  import { ownCard, type OwnCard, type OwnProfile } from "../lib/ownProfile";
  import { profilePicture } from "../lib/profilePicture.svelte";
  import ArtistGrid from "../lib/components/ArtistGrid.svelte";
  import ArtistIndex from "../lib/components/ArtistIndex.svelte";
  import ArtistRecord from "../lib/components/ArtistRecord.svelte";
  import { findOrClosest } from "../lib/closestQuery";
  import Corrected from "../lib/components/Corrected.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import { tidalDtoRef } from "../lib/refs";
  import { sortMemory } from "../lib/sortMemory.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { t } from "../lib/i18n.svelte";

  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  // Cached visits render complete on the first frame; a list that had to load
  // rises in (`.arrive`) with its count instead of snapping in.
  const source = favoriteArtistsSource();
  const cached = peek(source);
  const arrive = cached === undefined;
  let artists = $state<Artist[]>(cached ?? []);
  let loading = $state(cached === undefined);
  let error = $state("");
  let query = $state("");
  /// Date added (the default), Name A–Z or Z–A, remembered like a track list's sort
  /// (Settings, "Remember sorting").
  const SORT_KEY = "artists:tidal";
  const SORTS: readonly ArtistSort[] = ["date", "name", "name-desc"];
  const remembered = sortMemory()?.choice(SORT_KEY);
  let sortMode = $state<ArtistSort>(SORTS.includes(remembered as ArtistSort) ? (remembered as ArtistSort) : "date");

  // The account's own profile leads the page: it is never a favorite (TIDAL
  // has no following yourself), so the favorites list alone never shows it.
  // Each half waits on nothing but itself: the favorites show while the
  // profile loads or if it fails, and the own card shows while the favorites
  // load or if they fail (issue #10).
  const meSource = myProfileSource();
  let me = $state<OwnProfile | null>(peek(meSource) ?? null);
  // A picture just changed in the editor shows before TIDAL's record follows.
  const mine = $derived(
    ownCard(
      me?.artist
        ? { ...me, artist: { ...me.artist, picture: profilePicture.for(me.artist.id, me.artist.picture) } }
        : me,
    ),
  );
  // Each artist once: the grid is keyed by id, and a repeated row (TIDAL's
  // windows can repeat one; the backend drops them too) made it throw and
  // stay on "Loading…" (issue #10).
  const others = $derived.by(() => {
    const seen = new Set<number>();
    if (mine?.artistId != null) seen.add(mine.artistId);
    return artists.filter((artist) => !seen.has(artist.id) && seen.add(artist.id));
  });
  const mineShown = $derived(
    mine && mine.name.toLowerCase().includes(query.trim().toLowerCase()) ? mine : null,
  );

  const matching = (text: string) => visibleArtists(others, text, sortMode);
  /// The own profile answers what was typed too: then nothing was mistyped.
  const found = $derived(
    mineShown
      ? { rows: matching(query), corrected: null }
      : findOrClosest(query, matching, () => others.map((artist) => artist.name)),
  );
  const shown = $derived(found.rows);
  const indexOf = memoizedBy(
    (artist: Artist): IndexArtist => ({
      key: tidalDtoRef(artist.id),
      ref: tidalDtoRef(artist.id),
      name: artist.name,
      picture: artist.picture ?? artist.cover_fallback,
      covers: [],
    }),
  );
  /// Name order reads as an index, one section per letter.
  const groups = $derived(sortMode === "date" ? null : groupArtists(shown.map(indexOf)));
  /// The own profile leads the index too, with no letter.
  const leadEntry = $derived<IndexArtist | null>(
    mineShown
      ? {
          key: mineShown.artistId != null ? tidalDtoRef(mineShown.artistId) : "profile:me",
          ref: mineShown.artistId != null ? tidalDtoRef(mineShown.artistId) : null,
          name: mineShown.name,
          picture: mineShown.picture,
          covers: [],
          sub: t("profile.yours"),
        }
      : null,
  );

  function setSort(value: ArtistSort) {
    sortMode = value;
    sortMemory()?.setChoice(SORT_KEY, value);
  }

  async function load() {
    if (peek(source) === undefined) loading = true;
    error = "";
    try {
      await loadCached(source, (list) => (artists = list));
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function loadMe() {
    try {
      await loadCached(meSource, (value) => (me = value));
    } catch {
      // No own card; the favorites still show.
    }
  }

  $effect(() => {
    untrack(() => {
      void load();
      void loadMe();
    });
  });
</script>

<!-- In Date added order each artist is a round portrait (ArtistRecord; a record in
     the Hi-Fi Rack); in name order the page is an index with a panel (ArtistIndex). -->
{#snippet records(list: Artist[])}
  {#each list as artist (artist.id)}
    <ArtistRecord
      picture={artist.picture ?? artist.cover_fallback}
      name={artist.name}
      onclick={() => nav.goto({ name: "artist", id: tidalDtoRef(artist.id) })}
    />
  {/each}
{/snippet}

<!-- The own profile: the first record, captioned "Your profile". Without an
     artist TIDAL has no page for it, so the card is not a button. -->
{#snippet own(card: OwnCard)}
  {@const artistId = card.artistId}
  <ArtistRecord
    picture={card.picture}
    name={card.name}
    sub={t("profile.yours")}
    onclick={artistId != null ? () => nav.goto({ name: "artist", id: tidalDtoRef(artistId) }) : undefined}
  />
{/snippet}

<div class="profiles">
  <header class="page-head">
    <!-- The count sits under the title, as on Albums and Playlists. -->
    <div class="title-block">
      <h2>{t("nav.profiles")}</h2>
      <!-- Space held while loading (no "0 artists" flash, no header reflow). -->
      <span
        class="summary tnum"
        class:arrive={arrive && !loading}
        style:visibility={loading || error ? "hidden" : undefined}
      >{t("profiles.count", { count: others.length })}</span>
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
  </header>
  {#if found.corrected !== null}<Corrected query={found.corrected} />{/if}

  <!-- The own card does not wait on the favorites: it holds its place (first,
       top left) over the loading or error line, and the grid fills in around
       it. -->
  {#if loading || error}
    {#if mineShown}
      <div class="own-row"><ArtistGrid>{@render own(mineShown)}</ArtistGrid></div>
    {/if}
    <div class="status">
      {#if loading}
        <Loading />
      {:else}
        <ErrorState message={error} onRetry={load} />
      {/if}
    </div>
  {:else if others.length === 0 && !mine}
    <EmptyState message={t("profiles.empty")} />
  {:else if shown.length === 0 && !mineShown}
    <p class="muted empty">{t("profiles.noMatch", { query: query.trim() })}</p>
  {:else if groups}
    <!-- Name order: the index and its panel, the own profile leading (ArtistIndex,
         shared with Local's Artists). -->
    <ArtistIndex
      {groups}
      lead={leadEntry}
      {toasts}
      onOpen={(artist) => {
        if (artist.ref) nav.goto({ name: "artist", id: artist.ref });
      }}
      onOpenRoute={(route) => nav.goto(route)}
      {arrive}
    />
  {:else}
    <!-- Date added: the round portraits in one plain grid, the own card first. -->
    <ArtistGrid {arrive}>
      {#if mineShown}{@render own(mineShown)}{/if}
      {@render records(shown)}
    </ArtistGrid>
  {/if}
</div>

<style>
  /* Albums' inset and shelf: a wider gutter than the shared page one, so the
     grid sits off the sidebar and the window edge. */
  .profiles {
    container-type: inline-size;
    padding-inline: 24px;
    padding-bottom: 32px;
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
  .empty {
    margin-top: 48px;
  }

  /* The loading or error line under the own card while the favorites load. */
  .own-row + .status {
    margin-top: 18px;
  }
</style>
