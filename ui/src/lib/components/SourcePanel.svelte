<script lang="ts">
  import type { CardRow } from "../cardRows";
  import type { Favorites } from "../favorites.svelte";
  import type { Nav } from "../nav.svelte";
  import type { Player } from "../player.svelte";
  import type { PlaylistActions } from "../playlists.svelte";
  import type { TrackRow } from "../rows";
  import { blockIsEmpty, TOP_SHOW, type BlockKind } from "../searchBlocks";
  import type { PanelData } from "../searchTabs";
  import type { Toasts } from "../toasts.svelte";
  import { createTrackView } from "../trackView.svelte";
  import { t } from "../i18n.svelte";
  import Carousel from "./Carousel.svelte";
  import Corrected from "./Corrected.svelte";
  import EmptyState from "./EmptyState.svelte";
  import ErrorState from "./ErrorState.svelte";
  import GenreHits from "./GenreHits.svelte";
  import Icon from "./Icon.svelte";
  import Loading from "./Loading.svelte";
  import MediaCard from "./MediaCard.svelte";
  import SourceNotice from "./SourceNotice.svelte";
  import TrackTable from "./TrackTable.svelte";

  /// The tracks a source's own tab previews before its See all.
  const TAB_PREVIEW = 8;

  let {
    name,
    data,
    query,
    kind,
    compact = false,
    onKind,
    onPlay,
    onRetry,
    onSetUp,
    nav,
    player,
    favorites,
    playlistActions,
    toasts,
  }: {
    /// The source's name, for its state line.
    name: string;
    data: PanelData;
    /// The query the rows answer; the empty line names it.
    query: string;
    kind: BlockKind;
    /// A Top block: a few of each type, and each See all opens the source's tab.
    compact?: boolean;
    onKind: (kind: BlockKind) => void;
    /// Plays from a track of the block, or from its first track; `shuffle` plays it shuffled.
    onPlay: (track: TrackRow | undefined, shuffle: boolean) => void;
    onRetry?: () => void;
    onSetUp?: () => void;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    toasts: Toasts;
  } = $props();

  const previewCount = $derived(compact ? TOP_SHOW.tracks : TAB_PREVIEW);
  /// The overview's table takes the first rows of the block; the full one takes all.
  const preview = createTrackView(() => (data.block?.tracks ?? []).slice(0, previewCount));
  const full = createTrackView(() => data.block?.tracks ?? []);

  const albums = $derived(
    data.block ? (compact ? data.block.albums.slice(0, TOP_SHOW.albums) : data.block.albums) : [],
  );
  const artists = $derived(
    data.block ? (compact ? data.block.artists.slice(0, TOP_SHOW.artists) : data.block.artists) : [],
  );
  const playing = $derived(player.state.current?.track_id ?? null);

  function open(card: CardRow): (() => void) | undefined {
    const route = card.route;
    return route ? () => nav.goto(route) : undefined;
  }
</script>

{#snippet actions()}
  <button
    class="list-action"
    onclick={() => onPlay(undefined, true)}
    aria-label={t("menu.shuffle")}
    title={t("menu.shuffle")}
  ><Icon name="shuffle" size={16} /></button>
  <button
    class="list-action"
    onclick={() => onPlay(undefined, false)}
    aria-label={t("artist.playAll")}
    title={t("artist.playAll")}
  ><Icon name="play" size={16} /></button>
{/snippet}

{#if data.notice}
  <SourceNotice {name} notice={data.notice} {onSetUp} />
{:else if data.block && blockIsEmpty(data.block)}
  {#if data.busy}
    <Loading label={t("search.searching")} />
  {:else}
    <EmptyState message={t("search.noResults", { query })} />
  {/if}
{:else if data.block}
  {#if data.block.corrected !== null}<Corrected query={data.block.corrected} />{/if}
  {#if kind === "all"}
    {#if data.block.genres.length > 0}
      <GenreHits genres={data.block.genres} onOpen={(genre) => nav.goto({ name: "local-tracks", genres: [genre] })} />
    {/if}
    {#if data.block.tracks.length > 0}
      <section class="tracks">
        <div class="list-head">
          <h3>{t("route.tracks")}</h3>
          {#if data.block.tracks.length > previewCount}
            <button
              type="button"
              class="view-all"
              aria-label={t("search.seeAllKind", { kind: "tracks" })}
              onclick={() => onKind("tracks")}
            >{t("search.seeAll")}</button>
          {/if}
          {@render actions()}
        </div>
        <TrackTable
          view={preview}
          {nav}
          {favorites}
          {toasts}
          maxHeight="none"
          {compact}
          onPlay={(index) => onPlay(preview.items[index], false)}
          onAddToPlaylist={(track) => playlistActions.openPicker([track])}
          onAddManyToPlaylist={(tracks) => playlistActions.openPicker(tracks)}
          playingTrackId={playing}
          playbackRunning={player.state.playing}
        />
      </section>
    {/if}
    {#if albums.length > 0}
      <section class="block">
        <Carousel title={t("route.albums")}>
          {#snippet controls()}
            <button
              type="button"
              class="view-all"
              aria-label={t("search.seeAllKind", { kind: "albums" })}
              onclick={() => onKind("albums")}
            >{t("search.seeAll")}</button>
          {/snippet}
          {#each albums as card (card.id)}
            <MediaCard {card} variant="carousel" onclick={open(card)} />
          {/each}
        </Carousel>
      </section>
    {/if}
    {#if artists.length > 0}
      <section class="block">
        <Carousel title={t("route.profiles")}>
          {#snippet controls()}
            <button
              type="button"
              class="view-all"
              aria-label={t("search.seeAllKind", { kind: "artists" })}
              onclick={() => onKind("artists")}
            >{t("search.seeAll")}</button>
          {/snippet}
          {#each artists as card (card.id)}
            <MediaCard {card} variant="carousel" onclick={open(card)} />
          {/each}
        </Carousel>
      </section>
    {/if}
  {:else if kind === "tracks"}
    {#if data.block.tracks.length === 0}
      <EmptyState message={t("search.noKind", { kind: "tracks", query })} />
    {:else}
      <div class="list-head">
        <h3>{t("route.tracks")}</h3>
        {@render actions()}
      </div>
      <TrackTable
        view={full}
        {nav}
        {favorites}
        {toasts}
        maxHeight="none"
        onPlay={(index) => onPlay(full.items[index], false)}
        onAddToPlaylist={(track) => playlistActions.openPicker([track])}
        onAddManyToPlaylist={(tracks) => playlistActions.openPicker(tracks)}
        playingTrackId={playing}
        playbackRunning={player.state.playing}
      />
    {/if}
  {:else if kind === "albums"}
    {#if data.block.albums.length === 0}
      <EmptyState message={t("search.noKind", { kind: "albums", query })} />
    {:else}
      <div class="grid pane">
        {#each data.block.albums as card (card.id)}
          <MediaCard {card} variant="tile" onclick={open(card)} />
        {/each}
      </div>
    {/if}
  {:else if data.block.artists.length === 0}
    <EmptyState message={t("search.noKind", { kind: "artists", query })} />
  {:else}
    <div class="grid pane">
      {#each data.block.artists as card (card.id)}
        <MediaCard {card} variant="tile" onclick={open(card)} />
      {/each}
    </div>
  {/if}
{:else if data.error}
  <ErrorState message={data.error} onRetry={onRetry} />
{:else if data.busy}
  <Loading label={t("search.searching")} />
{/if}

<style>
  .block {
    margin-bottom: 24px;
  }
  .tracks {
    margin-bottom: 24px;
  }
  /* As in the carousels' heads: the heading takes the row, and "See all" sits
     at its end before the play buttons. */
  .list-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .list-head h3 {
    flex: 1;
    min-width: 0;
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
  .list-action:hover {
    color: var(--text);
  }
  .view-all {
    margin-right: 6px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .view-all:hover {
    color: var(--text);
  }
  /* A type on its own: the collection-grid recipe, as the TIDAL tab's. */
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: 18px 14px;
  }
</style>
