<script lang="ts">
  import { untrack } from "svelte";
  import { api, type ArtistDetail, type TrackSummary } from "../lib/api";
  import { albumCardFromSummary } from "../lib/cardRows";
  import ArtistHero from "../lib/components/ArtistHero.svelte";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import { createPagedList, LIBRARY_BULK, LIBRARY_PAGE } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, memoizedBy } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import type { Nav } from "../lib/nav.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlayFrom } from "../lib/playSource.svelte";
  import type { ArtistRef } from "../lib/refs";
  import type { TrackRow } from "../lib/rows";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { t } from "../lib/i18n.svelte";

  /// A Local artist's page: the header and heart, the albums as cards, and the
  /// artist's tracks, paged from the library and sorted by album.
  let {
    id,
    nav,
    player,
    favorites,
    toasts,
    playlistActions,
  }: {
    id: ArtistRef;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    toasts: Toasts;
    /// "Add to playlist" for a track: an OxiTide playlist takes it (V2-D21).
    playlistActions?: PlaylistActions;
  } = $props();

  let detail = $state<ArtistDetail | null>(null);
  let loading = $state(true);
  let error = $state("");
  /// The artist's mix (V2-D15; named and drawn as TIDAL's *Artist mix*): its id once the backend says it has
  /// tracks to play (it needs a few the user has not worn out), else null and no button.
  let moreMixId = $state<string | null>(null);

  const tracks = createPagedList<TrackSummary>(
    (offset, limit) =>
      api.libraryTracks(LOCAL_SOURCE, { sort: "album", direction: "ascending", artist: id, page: { offset, limit } }),
    LIBRARY_PAGE,
    LIBRARY_BULK,
  );

  const rows = $derived<TrackRow[]>([...tracks.items]);
  // svelte-ignore state_referenced_locally
  const view = createTrackView(
    () => rows,
    async () => {
      await tracks.ensureAll();
      if (tracks.error !== "") throw new Error(libraryErrorMessage(tracks.error));
    },
    { memoryKey: `local-artist:${id}` },
  );
  const origin = $derived<PlayFrom | null>(
    detail ? { kind: "artist", name: detail.artist.name, route: { name: "artist", id } } : null,
  );

  const albumCardOf = memoizedBy(albumCardFromSummary);
  const albumCards = $derived(detail ? detail.albums.map(albumCardOf) : []);

  async function load() {
    loading = true;
    error = "";
    tracks.reset();
    try {
      detail = await api.libraryArtist(id);
      await tracks.loadMore();
    } catch (e) {
      error = String(e);
      detail = null;
    } finally {
      loading = false;
    }
    void loadMoreMix();
  }

  /// Asked after the page shows, so the page never waits on it; a failure leaves the
  /// button out and the page as it was.
  async function loadMoreMix() {
    moreMixId = null;
    if (detail === null) return;
    try {
      const page = await api.localArtistMix(id, { offset: 0, limit: 1 });
      moreMixId = page.mix.track_count > 0 ? page.mix.id : null;
    } catch {
      moreMixId = null;
    }
  }

  $effect(() => {
    untrack(() => {
      void load();
    });
  });

  // The tag editor saved files: the albums and the tracks are read again.
  $effect(() =>
    tagEditor.onSaved(() => {
      untrack(() => void load());
    }),
  );

  async function playFrom(index: number) {
    const clicked = view.items[index];
    await tracks.ensureAll();
    if (tracks.error !== "") return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    playLocalRows(origin, view.items, start, toasts);
  }

  async function playAll(shuffle: boolean) {
    await tracks.ensureAll();
    if (tracks.error !== "") return;
    playLocalRows(origin, view.items, 0, toasts, shuffle);
  }
</script>

{#if loading}
  <Loading />
{:else if error}
  <ErrorState message={libraryErrorMessage(error)} onRetry={load} />
{:else if detail}
  {@const data = detail}
  <!-- A scrolling page as TIDAL's artist page is (not .view-fill: its albums and tracks are
       taller than the window, and a fill page gives up the clearance above the player bar). -->
  <div class="artist-page">
    <!-- TIDAL's artist head: the portrait, its blurred backdrop and tint, the big name, Play,
         Shuffle and the heart. A Local artist has no TIDAL profile, so no bio, links or fans:
         the album count takes the fans' place, or the track count for an artist with no
         album of its own (a guest on someone else's). -->
    <ArtistHero
      artist={{ name: data.artist.name, picture: data.artist.art ?? null }}
      opens={id}
      covers={data.artist.covers ?? []}
      profile={null}
      stats={data.albums.length > 0
        ? t("albums.count", { count: data.albums.length })
        : t("common.trackCount", { count: tracks.total })}
      disabled={view.items.length === 0 && tracks.done}
      favorite={{ active: favorites.hasArtist(id), onToggle: () => void favorites.toggleArtist(id) }}
      onPlay={() => playAll(false)}
      onShuffle={() => playAll(true)}
      onOpenLink={() => {}}
    >
      {#snippet actions()}
        {#if moreMixId !== null}
          {@const mixId = moreMixId}
          <DetailAction
            icon="disc-3"
            label={t("artist.mix")}
            title={t("artist.openMix")}
            onclick={() => nav.goto({ name: "local-mix", id: mixId })}
          />
        {/if}
      {/snippet}
    </ArtistHero>
    {#if albumCards.length > 0}
      <section class="shelf">
        <h3>{t("route.albums")}</h3>
        <div class="album-grid pane" role="list">
          {#each albumCards as card (card.id)}
            <div class="cell" role="listitem">
              <MediaCard {card} variant="tile" onclick={() => { if (card.route) nav.goto(card.route); }} />
            </div>
          {/each}
        </div>
      </section>
    {/if}
    <section class="shelf">
      <h3>{t("route.tracks")}</h3>
      <TrackTable
        {view}
        {nav}
        {favorites}
        {toasts}
        kind="artist"
        onPlay={playFrom}
        onAddToPlaylist={playlistActions ? (track) => playlistActions.openPicker([track]) : undefined}
        onAddManyToPlaylist={playlistActions ? (picked) => playlistActions.openPicker(picked) : undefined}
        onEndReached={() => {
          if (!tracks.loading && !tracks.done) void tracks.loadMore();
        }}
        playingTrackId={player.state.current?.track_id ?? null}
        playbackRunning={player.state.playing}
      />
      {#if tracks.error !== ""}
        <ErrorState message={libraryErrorMessage(tracks.error)} onRetry={() => tracks.loadMore()} />
      {/if}
    </section>
  </div>
{:else}
  <EmptyState message={t("local.error.notFound")} />
{/if}

<style>
  .artist-page {
    container-type: inline-size;
  }
  /* TIDAL's artist shelves: the app's h3 over each section, 28px between them, and the
     same rise as they show. */
  .shelf {
    margin-top: 20px;
    margin-bottom: 28px;
    animation: shelf-in var(--dur-view) var(--ease-enter) backwards;
  }
  @keyframes shelf-in {
    from {
      opacity: 0;
      transform: translateY(var(--rise));
    }
  }
  /* The album cards: the Local albums grid's column steps (a container query). */
  .album-grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 6), minmax(0, 1fr));
    gap: 18px 14px;
  }
  @container (max-width: 920px) {
    .album-grid { --cols: 5; }
  }
  @container (max-width: 760px) {
    .album-grid { --cols: 4; }
  }
  @container (max-width: 600px) {
    .album-grid { --cols: 3; }
  }
  @container (max-width: 440px) {
    .album-grid { --cols: 2; }
  }
  .cell {
    min-width: 0;
  }
  .album-grid :global(.media.tile) {
    padding: 10px;
  }
</style>
