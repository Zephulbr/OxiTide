<script lang="ts">
  import { untrack } from "svelte";
  import { api, type TrackSummary } from "../lib/api";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import GenreTagFilter from "../lib/components/GenreTagFilter.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import type { Nav } from "../lib/nav.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { PlayFrom } from "../lib/playSource.svelte";
  import type { TrackRow } from "../lib/rows";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { t } from "../lib/i18n.svelte";
  import { joinNames } from "../lib/tagHealthIssues";

  let {
    genres = [],
    nav,
    player,
    favorites,
    toasts,
    playlistActions,
  }: {
    /// The route's genres, none for every track: a search's genre opens here, and the tags of the
    /// page's own filter are written into the route.
    genres?: string[];
    nav: Nav;
    player: Player;
    favorites: Favorites;
    toasts: Toasts;
    /// "Add to playlist" for a track: an OxiTide playlist takes it (V2-D21).
    playlistActions?: PlaylistActions;
  } = $props();

  /// The player bar's "From" line for plays started here.
  const origin = $derived<PlayFrom>(
    genres.length === 0
      ? { kind: "section", name: t("route.tracks"), route: { name: "local-tracks" } }
      : { kind: "section", name: joinNames([...genres]), route: { name: "local-tracks", genres } },
  );

  /// Pages come from `library_tracks` in the library's title order. Sorting and
  /// filtering the table need every row, so the view loads the rest first.
  const list = createPagedList<TrackSummary>((offset, limit) =>
    api.libraryTracks(LOCAL_SOURCE, {
      sort: "title",
      direction: "ascending",
      genres: genres.length === 0 ? undefined : [...genres],
      page: { offset, limit },
    }),
  );

  const rows = $derived<TrackRow[]>([...list.items]);
  const view = createTrackView(
    () => rows,
    async () => {
      await list.ensureAll();
      if (list.error !== "") throw new Error(libraryErrorMessage(list.error));
    },
    { memoryKey: "local-tracks" },
  );

  function restart() {
    list.reset();
    void list.loadMore();
  }

  // Other genres are another list; the page stays (its key is the route's name).
  const wanted = $derived(JSON.stringify(genres));
  $effect(() => {
    void wanted;
    untrack(restart);
  });

  // The tag editor saved files: the list is read again (its titles, order and genres may have changed).
  $effect(() => tagEditor.onSaved(() => untrack(restart)));

  async function playFrom(index: number) {
    const clicked = view.items[index];
    await list.ensureAll();
    if (list.error !== "") return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    playLocalRows(origin, view.items, start, toasts);
  }

  async function playAll(shuffle: boolean) {
    await list.ensureAll();
    if (list.error !== "") return;
    playLocalRows(origin, view.items, 0, toasts, shuffle);
  }
</script>

{#snippet filterBar()}
  <GenreTagFilter
    {view}
    tags={genres}
    load={(within) => api.libraryGenres(LOCAL_SOURCE, within)}
    onTags={(next) => nav.replace(next.length === 0 ? { name: "local-tracks" } : { name: "local-tracks", genres: next })}
  />
{/snippet}

<div class="view-fill">
  <div class="list-head">
    <h2>{t("route.tracks")}</h2>
    <button
      class="list-action"
      onclick={() => playAll(true)}
      disabled={view.items.length === 0 && list.done}
      aria-label={t("menu.shuffle")}
      title={t("menu.shuffle")}
    ><Icon name="shuffle" size={16} /></button>
    <button
      class="list-action"
      onclick={() => playAll(false)}
      disabled={view.items.length === 0 && list.done}
      aria-label={t("artist.playAll")}
      title={t("artist.playAll")}
    ><Icon name="play" size={16} /></button>
  </div>
  <p class="list-meta">
    <!-- A word filters the rows that are there; the tags are the library's own count. -->
    <span class="muted">{t("common.trackCount", { count: view.filter.trim() !== "" && list.done ? view.items.length : list.total })}</span>
  </p>
  <TrackTable
    {view}
    {filterBar}
    {nav}
    {favorites}
    {toasts}
    fill
    kind="library"
    onPlay={playFrom}
    onAddToPlaylist={playlistActions ? (track) => playlistActions.openPicker([track]) : undefined}
    onAddManyToPlaylist={playlistActions ? (picked) => playlistActions.openPicker(picked) : undefined}
    onEndReached={() => {
      if (!list.loading && !list.done) void list.loadMore();
    }}
    playingTrackId={player.state.current?.track_id ?? null}
    playbackRunning={player.state.playing}
  />
  {#if list.error !== ""}
    <ErrorState message={libraryErrorMessage(list.error)} onRetry={restart} />
  {/if}
</div>

<style>
  .list-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  /* Not a .page-head, so it takes the page-title size itself (app.css). */
  .list-head h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--page-title-size, 32px);
    line-height: 1.1;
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
  .list-action:disabled {
    opacity: 0.4;
  }
  .list-meta {
    display: flex;
    align-items: center;
    gap: 6px;
  }
</style>
