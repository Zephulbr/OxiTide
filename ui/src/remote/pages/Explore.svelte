<script lang="ts">
  import { untrack } from "svelte";
  import type { AlbumSummary, ArtistSummary } from "../../lib/api";
  import { withoutVideoLinks } from "../../lib/pageLinks";
  import BestMatch from "../components/BestMatch.svelte";
  import Corrected from "../components/Corrected.svelte";
  import Loader from "../components/Loader.svelte";
  import Sections from "../components/Sections.svelte";
  import Shelf from "../components/Shelf.svelte";
  import TrackRow from "../components/TrackRow.svelte";
  import { useRemote } from "../context";
  import { localAlbumTile, localArtistTile } from "../convert";
  import { t, type RemoteKey } from "../i18n.svelte";
  import { localMixTiles } from "../local";
  import { motion } from "../motion";
  import { kindsIn, type SearchKind } from "../search.svelte";
  import type { Source } from "../sources.svelte";

  /// Browsing and search in one (RM2-D24): what you type in the bar at the bottom takes the place of what there is
  /// to browse. TIDAL's side and the PC's own files each have both.
  const { api, actions, search, sources } = useRemote();

  const NAMES = {
    tracks: "library.tracks",
    albums: "library.albums",
    artists: "library.artists",
    playlists: "library.playlists",
  } as const satisfies Record<SearchKind, RemoteKey>;
  /// So many songs before the other kinds; the rest behind a key.
  const FIRST = 4;

  // Another source, by hand or because the PC's changed: its answer, and its things to browse from now on.
  const seen = $state<Record<Source, boolean>>({ tidal: false, local: false });
  $effect.pre(() => {
    seen[search.source] = true;
    untrack(() => search.look(0));
  });

  const found = $derived(search.found);
  const kinds = $derived(found ? kindsIn(found) : []);
  const rows = $derived(found?.tracks ?? []);
  const shownRows = $derived(search.kind === "tracks" ? rows : rows.slice(0, FIRST));

  let results = $state<HTMLElement | null>(null);
  let browse = $state<HTMLElement | null>(null);
  let last = untrack(() => search.source);
  // They come in from the side the finger went to.
  $effect(() => {
    if (search.source === last) return;
    last = search.source;
    if (motion(1) === 0) return;
    const from = `${untrack(() => search.way) * 36}px 0`;
    for (const el of [results, browse]) {
      el?.animate?.([{ opacity: 0, translate: from }, { opacity: 1, translate: "none" }], {
        duration: 280,
        easing: "cubic-bezier(0.2, 0.7, 0.3, 1)",
      });
    }
  });

  async function loadLocal() {
    const page = { offset: 0, limit: 12 };
    const [albums, mixes, artists] = await Promise.all([
      api.libraryAlbums({ sort: "recently_added", direction: "descending", page }).then((it) => it.items),
      localMixTiles(api).catch(() => []),
      api
        .libraryArtists({ include_track_artists: false, page })
        .then((it) => it.items)
        .catch((): ArtistSummary[] => []),
    ]);
    return { albums: albums as AlbumSummary[], mixes: mixes.slice(0, 6), artists };
  }

  /// A result was used: the search was worth keeping. (A link's page opens by the window's own listener.)
  function used(event: MouseEvent) {
    if (event.target instanceof Element && event.target.closest("a, .main, .best .key")) search.remember();
  }
</script>

<div class="page explore">
  <h1 class="tab-title">{t("feed.explore")}</h1>

  {#if search.asking}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="results" bind:this={results} onclick={used}>
      {#if search.error}
        <div class="none">
          <p class="muted">{search.error}</p>
          <button class="pill" onclick={() => search.look(0)}>{t("common.retry")}</button>
        </div>
      {:else if !found}
        <p class="muted" role="status">{t("search.searching")}</p>
      {:else if kinds.length === 0}
        <div class="none" role="status">
          <p>{t("search.noResults", { query: search.query.trim() })}</p>
          {#if sources.both}
            <button class="key else" onclick={() => search.use(search.other())}>
              {t(search.source === "tidal" ? "search.tryLocal" : "search.tryTidal")}
            </button>
          {/if}
        </div>
      {:else}
        {#if found.corrected !== null}<Corrected query={found.corrected} />{/if}
        {#if kinds.length > 1}
          <div class="chips" role="group" aria-label={t("feed.browse")}>
            <button class="key" class:primary={search.kind === null} aria-pressed={search.kind === null} onclick={() => (search.kind = null)}>
              {t("search.all")}
            </button>
            {#each kinds as kind (kind)}
              <button class="key" class:primary={search.kind === kind} aria-pressed={search.kind === kind} onclick={() => (search.kind = kind)}>
                {t(NAMES[kind])}
              </button>
            {/each}
          </div>
        {/if}
        {#if search.kind === null && found.best}<BestMatch best={found.best} />{/if}
        {#if (search.kind === null || search.kind === "tracks") && rows.length > 0}
          <h2 class="section-title">{t("library.tracks")}</h2>
          {#each shownRows as row, i (`${row.trackId}-${i}`)}
            <TrackRow track={row} index={i} onplay={() => actions.play(rows, i)} />
          {/each}
          {#if shownRows.length < rows.length}
            <button class="rest" onclick={() => (search.kind = "tracks")}>{t("search.moreTracks")}</button>
          {/if}
        {/if}
        {#each ["albums", "artists", "playlists"] as const as kind (kind)}
          {#if (search.kind === null || search.kind === kind) && found[kind].length > 0}
            <Shelf title={t(NAMES[kind])} tiles={found[kind]} grid={search.kind === kind} />
          {/if}
        {/each}
      {/if}
    </div>
  {/if}

  <!-- Kept while a search covers it, so clearing the bar is instant. -->
  <div hidden={search.asking} bind:this={browse}>
    {#if seen.tidal}
      <div hidden={search.source !== "tidal"}>
        <Loader load={async () => withoutVideoLinks(await api.getExplore())}>
          {#snippet children(sections)}
            <Sections {sections} />
          {/snippet}
        </Loader>
      </div>
    {/if}
    {#if seen.local}
      <div hidden={search.source !== "local"}>
        <Loader load={loadLocal}>
          {#snippet children({ albums, mixes, artists })}
            {#if albums.length > 0}<Shelf title={t("explore.newLocal")} tiles={albums.map(localAlbumTile)} />{/if}
            {#if mixes.length > 0}<Shelf title={t("explore.localMixes")} tiles={mixes} grid />{/if}
            {#if artists.length > 0}<Shelf title={t("library.artists")} tiles={artists.map(localArtistTile)} />{/if}
            {#if albums.length + mixes.length + artists.length === 0}<p class="muted">{t("common.empty")}</p>{/if}
          {/snippet}
        </Loader>
      </div>
    {/if}
  </div>
</div>

<style>
  /* The search bar lies over the small player here. */
  .explore {
    padding-bottom: calc(var(--remote-page-end) + 62px);
  }
  .results {
    margin-top: 10px;
  }
  .none {
    padding: 20px 0;
  }
  .none p {
    margin: 0 0 12px;
    font-size: 17px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .else {
    height: 44px;
    padding: 0 18px;
    border-radius: 999px;
    font-size: 14px;
    font-weight: 650;
  }
  .rest {
    width: 100%;
    min-height: 44px;
    text-align: left;
    font-size: 14px;
    font-weight: 650;
    color: var(--accent);
  }
</style>
