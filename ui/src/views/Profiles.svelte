<script lang="ts">
  import { untrack } from "svelte";
  import type { Artist } from "../lib/api";
  import { load as loadCached, peek } from "../lib/viewCache";
  import { favoriteArtistsSource, myProfileSource } from "../lib/viewData";
  import { groupArtists, visibleArtists, type ArtistSort } from "../lib/artistSort";
  import { ownCard, type OwnCard, type OwnProfile } from "../lib/ownProfile";
  import { profilePicture } from "../lib/profilePicture.svelte";
  import ArtistRecord from "../lib/components/ArtistRecord.svelte";
  import CrateDivider from "../lib/components/CrateDivider.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import SortSelect from "../lib/components/SortSelect.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import { tidalDtoRef } from "../lib/refs";
  import { t } from "../lib/i18n.svelte";

  let { nav }: { nav: Nav } = $props();

  // Cached visits render complete on the first frame; a list that had to load
  // rises in (`.arrive`) with its count instead of snapping in.
  const source = favoriteArtistsSource();
  const cached = peek(source);
  const arrive = cached === undefined;
  let artists = $state<Artist[]>(cached ?? []);
  let loading = $state(cached === undefined);
  let error = $state("");
  let query = $state("");
  let sortMode = $state<ArtistSort>("date");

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

  const shown = $derived(visibleArtists(others, query, sortMode));
  const groups = $derived(sortMode === "date" ? null : groupArtists(shown));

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

<!-- Each artist is a round portrait (ArtistRecord; a record in the Hi-Fi Rack).
     In name order the letters are crate dividers. -->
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
      onchange={(value) => (sortMode = value as ArtistSort)}
    />
  </header>

  <!-- The own card does not wait on the favorites: it holds its place (first,
       top left) over the loading or error line, and the grid fills in around
       it. -->
  {#if loading || error}
    {#if mineShown}
      <div class="grid pane own-row">{@render own(mineShown)}</div>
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
    {#if mineShown}
      <div class="grid pane own-row" class:arrive>{@render own(mineShown)}</div>
    {/if}
    {#each groups as group (group.letter)}
      <CrateDivider letter={group.letter} count={group.artists.length} {arrive} />
      <div class="grid pane" class:arrive>{@render records(group.artists)}</div>
    {/each}
  {:else}
    <div class="grid pane" class:arrive>
      {#if mineShown}{@render own(mineShown)}{/if}
      {@render records(shown)}
    </div>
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
  /* Albums' columns: eight across a wide window, stepping down as the column
     narrows. A container query, not a JS count: the queue dock's glide
     measures layout synchronously (AGENTS.md). */
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 8), minmax(0, 1fr));
    gap: 18px 14px;
  }
  :global(.divider) + .grid {
    margin-top: 16px;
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

  /* Name order: the own card on its own row above the crate dividers (CrateDivider). */
  .own-row + :global(.divider) {
    margin-top: 28px;
  }
  /* The loading or error line under the own card while the favorites load. */
  .own-row + .status {
    margin-top: 18px;
  }
</style>
