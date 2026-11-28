<script lang="ts">
  import { untrack } from "svelte";
  import {
    api,
    type Album,
    type Artist,
    type PageItem,
  } from "../lib/api";
  import { trackRows } from "../lib/rows";
  import { albumCard, playlistsFromSections } from "../lib/artistPage";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import { edgeFade } from "../lib/edgeFade";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { ArtistTab, Nav } from "../lib/nav.svelte";
  import { cardRowFromPageItem, type CardRow } from "../lib/cardRows";
  import { createTrackPager } from "../lib/pager.svelte";
  import type { PlayFrom } from "../lib/playSource.svelte";
  import { tidalId, type ArtistRef } from "../lib/refs";
  import { claimPlay, createEarlyPlays, startPlay, startsEarly, type StartResult } from "../lib/contextPlay";
  import { playArtistRadio } from "../lib/radio";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { t, type MessageKey } from "../lib/i18n.svelte";

  let {
    id,
    tab,
    nav,
    player,
    favorites,
    playlistActions,
    toasts,
  }: {
    id: ArtistRef;
    tab: ArtistTab;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    toasts: Toasts;
  } = $props();

  /// TIDAL's numeric id behind the route's ref; another source has no TIDAL
  /// catalogue entry, so its tabs stay empty.
  const artistId = untrack(() => tidalId(id));
  const numericId = artistId ?? 0;

  const TABS: { id: ArtistTab; label: MessageKey }[] = [
    { id: "tracks", label: "route.tracks" },
    { id: "albums", label: "route.albums" },
    { id: "eps", label: "artist.singles" },
    { id: "appears", label: "artist.appearsOn" },
    { id: "playlists", label: "route.playlists" },
    { id: "mixes", label: "route.mixes" },
  ];

  type AlbumTab = "albums" | "eps" | "appears";
  const FILTERS: Record<AlbumTab, "albums" | "eps_and_singles" | "compilations"> = {
    albums: "albums",
    eps: "eps_and_singles",
    appears: "compilations",
  };

  let artist = $state<Artist | null>(null);
  let artistError = $state("");
  /// The player bar's "From artist" line for plays started here.
  const origin = $derived<PlayFrom | null>(
    artist ? { kind: "artist", name: artist.name, route: { name: "artist", id } } : null,
  );
  let albumLists = $state<Record<AlbumTab, Album[] | null>>({
    albums: null,
    eps: null,
    appears: null,
  });
  let albumErrors = $state<Record<AlbumTab, string>>({ albums: "", eps: "", appears: "" });
  let playlists = $state<PageItem[] | null>(null);
  let playlistsError = $state("");

  /// Cards convert once when their lists arrive; the template iterates them.
  const albumCardsOf = (list: Album[] | null) =>
    list?.map((album) => cardRowFromPageItem(albumCard(album))) ?? null;
  const albumCards = $derived({
    albums: albumCardsOf(albumLists.albums),
    eps: albumCardsOf(albumLists.eps),
    appears: albumCardsOf(albumLists.appears),
  });
  const playlistCards = $derived((playlists ?? []).map(cardRowFromPageItem));
  /// The artist's mix card, when TIDAL has one.
  const artistMixCard = $derived.by(() => {
    const mixId = artist?.mixes?.ARTIST_MIX;
    if (!artist || !mixId) return null;
    return cardRowFromPageItem({
      id: mixId,
      title: t("artist.mixNamed", { name: artist.name }),
      subtitle: t("artist.mix"),
      item_type: "MIX",
      artwork: artist.picture ?? artist.cover_fallback,
    });
  });

  /// A card's own click: the page its route names, when it names one.
  function cardOpen(card: CardRow): (() => void) | undefined {
    const route = card.route;
    return route ? () => nav.goto(route) : undefined;
  }

  // `{#key id}` in App resets this store when the artist changes, so the
  // initial id is captured once on purpose. The key is `artistTracksPager`'s,
  // so a list a search play loaded is this tab's too.
  const pager = untrack(() =>
    createTrackPager(`artist:${artistId ?? id}:tracks`, (offset, limit) =>
      api.getArtistTopTracksPage(numericId, offset, limit),
    ),
  );
  const rows = $derived(trackRows(pager.items));
  const view = untrack(() =>
    createTrackView(
      () => rows,
      async () => {
        await pager.ensureAll();
        if (pager.error) throw pager.error;
      },
      { memoryKey: `artist-all:${artistId ?? id}` },
    ),
  );

  const activeAlbumKind = $derived<AlbumTab | null>(
    tab === "albums" || tab === "eps" || tab === "appears" ? tab : null,
  );

  let tabsEl = $state<HTMLElement | null>(null);
  let indicator = $state({ left: 0, width: 0 });

  // Slide the underline to the active tab; observing the buttons keeps the
  // line aligned through resize and font swaps.
  $effect(() => {
    const row = tabsEl;
    const active = row?.querySelector<HTMLButtonElement>(`button[data-tab="${tab}"]`);
    if (!row || !active) return;
    const update = () => {
      indicator = { left: active.offsetLeft, width: active.offsetWidth };
    };
    update();
    const observer = new ResizeObserver(update);
    for (const button of row.querySelectorAll("button")) observer.observe(button);
    return () => observer.disconnect();
  });

  async function loadArtist() {
    if (artistId === null) return;
    artistError = "";
    try {
      artist = await api.getArtist(numericId);
    } catch (e) {
      artistError = String(e);
    }
  }

  async function loadAlbums(kind: AlbumTab) {
    if (artistId === null || albumLists[kind] !== null || albumErrors[kind] !== "") return;
    try {
      const list = await api.getArtistAlbumsAll(numericId, FILTERS[kind]);
      albumLists = { ...albumLists, [kind]: list };
    } catch (e) {
      albumErrors = { ...albumErrors, [kind]: String(e) };
    }
  }

  async function retryAlbums(kind: AlbumTab) {
    albumErrors = { ...albumErrors, [kind]: "" };
    await loadAlbums(kind);
  }

  async function loadPlaylists() {
    if (artistId === null || playlists !== null || playlistsError !== "") return;
    try {
      playlists = playlistsFromSections(await api.getArtistPage(numericId));
    } catch (e) {
      playlistsError = String(e);
    }
  }

  async function retryPlaylists() {
    playlistsError = "";
    await loadPlaylists();
  }

  $effect(() => {
    void loadArtist();
  });

  $effect(() => {
    if (tab !== "tracks") return;
    untrack(() => pager.loadMore());
  });

  $effect(() => {
    if (activeAlbumKind === null) return;
    void loadAlbums(activeAlbumKind);
  });

  $effect(() => {
    if (tab !== "playlists") return;
    void loadPlaylists();
  });

  function report(result: StartResult) {
    if (result === "hidden") toasts.show(t("queue.dropHidden"), { severity: "info" });
  }

  /// While the list loads in its own order, a play starts from the rows
  /// loaded so far and the rest joins once loaded (issue #7). A filter, a
  /// sort or Shuffle waits for the whole list; any play made meanwhile wins.
  const early = createEarlyPlays();

  async function playFrom(index: number) {
    const isLatest = claimPlay();
    if (startsEarly(pager, view)) {
      report(await early.play(pager, origin, view.items, index, isLatest));
      return;
    }
    const clicked = view.items[index];
    await pager.ensureAll();
    if (pager.error || !isLatest()) return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    report(await startPlay(origin, view.items, start, { isLatest }));
  }

  async function playAll(shuffle = false) {
    const isLatest = claimPlay();
    if (!shuffle && startsEarly(pager, view)) {
      report(await early.play(pager, origin, view.items, 0, isLatest));
      return;
    }
    await pager.ensureAll();
    if (pager.error || !isLatest()) return;
    report(await startPlay(origin, view.items, 0, { shuffle, isLatest }));
  }
</script>

<div class="view-fill">
  <div class="catalog-head">
    <span class="kicker">{t("card.artist")}</span>
    <h2>{artist?.name ?? "Artist"}</h2>
  </div>

  <nav class="tabs" aria-label={t("artist.sections")} bind:this={tabsEl}>
    {#each TABS as entry (entry.id)}
      <button
        class:active={tab === entry.id}
        data-tab={entry.id}
        aria-current={tab === entry.id ? "page" : undefined}
        onclick={() => nav.replace({ name: "artist-all", id, tab: entry.id })}
      >{t(entry.label)}</button>
    {/each}
    {#if indicator.width > 0}
      <span
        class="tab-underline"
        style:left="{indicator.left}px"
        style:width="{indicator.width}px"
      ></span>
    {/if}
  </nav>

{#if tab === "tracks"}
  <div class="list-head">
    <p class="muted tnum count">
      {#if pager.total > 0}{t("common.trackCount", { count: pager.total })}{:else}{t("artist.tracksUnknown")}{/if}
    </p>
    <button
      class="list-action"
      onclick={() => playAll(true)}
      disabled={view.items.length === 0}
      aria-label={t("menu.shuffle")}
      title={t("menu.shuffle")}
    ><Icon name="shuffle" size={16} /></button>
    <button
      class="list-action"
      onclick={() => playAll()}
      disabled={view.items.length === 0}
      aria-label={t("artist.playAll")}
      title={t("artist.playAll")}
    ><Icon name="play" size={16} /></button>
  </div>
  {#if pager.error}
    <ErrorState message={pager.error} onRetry={() => early.retry(pager)} />
  {:else if pager.items.length === 0 && pager.loading}
    <Loading />
  {:else if pager.items.length === 0 && pager.done}
    <EmptyState message={t("artist.noTracks")} />
  {:else}
    <TrackTable
      {view}
      kind="artist"
      {nav}
      {favorites}
      {toasts}
      fill
      onPlay={playFrom}
      onEndReached={() => void pager.loadMore()}
      onAddToPlaylist={(t) => playlistActions.openPicker([t])}
      onAddManyToPlaylist={(ts) => playlistActions.openPicker(ts)}
      playingTrackId={player.state.current?.track_id ?? null}
      playbackRunning={player.state.playing}
    />
  {/if}
{:else if activeAlbumKind}
  {@const kind = activeAlbumKind}
  {@const list = albumLists[kind]}
  <div class="tab-body edge-fade" use:edgeFade={{ watchChildren: true }}>
    {#if albumErrors[kind]}
      <ErrorState message={albumErrors[kind]} onRetry={() => retryAlbums(kind)} />
    {:else if list === null}
      <Loading />
    {:else if list.length === 0}
      <EmptyState message={t("artist.noReleases")} />
    {:else}
      <p class="muted tnum count">{t("artist.releaseCount", { count: list.length })}</p>
      <div class="grid">
        {#each albumCards[kind] ?? [] as card (card.id)}
          <MediaCard variant="tile" {card} onclick={cardOpen(card)} />
        {/each}
      </div>
    {/if}
  </div>
{:else if tab === "playlists"}
  <div class="tab-body edge-fade" use:edgeFade={{ watchChildren: true }}>
    {#if playlistsError}
      <ErrorState message={playlistsError} onRetry={retryPlaylists} />
    {:else if playlists === null}
      <Loading />
    {:else if playlists.length === 0}
      <EmptyState message={t("artist.noPlaylists")} />
    {:else}
      <p class="muted tnum count">{t("artist.playlistCount", { count: playlists.length })}</p>
      <div class="grid">
        {#each playlistCards as card (card.id)}
          <MediaCard variant="tile" {card} onclick={cardOpen(card)} />
        {/each}
      </div>
    {/if}
  </div>
{:else}
  <div class="tab-body edge-fade" use:edgeFade={{ watchChildren: true }}>
    {#if artistError}
      <ErrorState message={artistError} onRetry={loadArtist} />
    {:else if artist === null}
      <Loading />
    {:else}
      <div class="grid">
        {#if artistMixCard}
          <MediaCard variant="tile" card={artistMixCard} onclick={cardOpen(artistMixCard)} />
        {/if}
        <button class="radio-tile" onclick={() => void playArtistRadio(numericId, toasts, artist?.name)}>
          <span class="radio-icon" aria-hidden="true"><Icon name="radio" size={30} /></span>
          <span class="radio-title">{t("radio.artistRadio")}</span>
          <span class="radio-sub muted">{t("artist.radioSub", { name: artist.name })}</span>
        </button>
      </div>
    {/if}
  </div>
{/if}
</div>

<style>
  .catalog-head {
    margin-bottom: 12px;
  }
  .kicker {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.16em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  /* Not a .page-head, so it takes the page-title size itself (app.css). */
  .catalog-head h2 {
    margin: 0;
    font-size: var(--page-title-size, 32px);
    line-height: 1.1;
  }
  .tabs {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 26px;
    margin-bottom: 16px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    position: relative;
    height: 38px;
    padding: 0 2px;
    color: var(--text-muted);
    font-size: 14px;
    font-weight: 600;
  }
  .tabs button:hover {
    color: var(--text);
  }
  .tabs button.active {
    color: var(--text);
  }
  .tab-underline {
    position: absolute;
    bottom: -1px;
    left: 0;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
    transition:
      left var(--dur-state) var(--ease-in-out),
      width var(--dur-state) var(--ease-in-out);
  }
  .tab-body {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    /* .main drops its bottom padding for .view-fill pages, so this scroller
       clears the floating player bar itself (as History's does), and the
       list edge fade (app.css) hides what passes behind the bar. */
    padding-bottom: calc(var(--player-height) + 24px);
    --fade-clear: calc(var(--player-height) + 8px);
  }
  .list-head {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 8px;
  }
  .list-head .count {
    flex: 1;
    min-width: 0;
    margin: 0;
  }
  .list-action {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 1px solid var(--line);
    color: var(--text-muted);
  }
  .list-action:hover:not(:disabled) {
    color: var(--text);
  }
  .list-action:disabled {
    opacity: 0.5;
  }
  .count {
    margin: 0 0 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(192px, 1fr));
    gap: 16px 20px;
  }
  .radio-tile {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    padding: 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    color: inherit;
    text-align: left;
  }
  .radio-tile:hover {
    background: var(--surface-2);
  }
  .radio-icon {
    display: grid;
    place-items: center;
    width: 100%;
    aspect-ratio: 1;
    border-radius: var(--radius-card);
    background: linear-gradient(135deg, var(--surface-2), var(--surface-3));
    color: var(--text-muted);
  }
  .radio-title {
    font-weight: 500;
    font-size: 15px;
  }
  .radio-sub {
    font-size: 13px;
  }
</style>
