<script lang="ts">
  import { untrack } from "svelte";
  import { api, type LocalMixShelf, type TrackSummary } from "../lib/api";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import DetailHeader from "../lib/components/DetailHeader.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import MixMosaic from "../lib/components/MixMosaic.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { libraryErrorMessage } from "../lib/localLibrary";
  import { isMixGone, mixOrigin } from "../lib/localMixes";
  import { playLocalRows } from "../lib/localPlayback";
  import { mixTitle } from "../lib/mixTitle";
  import type { Nav } from "../lib/nav.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { TrackRow } from "../lib/rows";
  import type { Toasts } from "../lib/toasts.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { invalidate } from "../lib/viewCache";
  import { LOCAL_MIXES_KEY } from "../lib/viewData";
  import { t } from "../lib/i18n.svelte";

  /// One of Local's mixes (V2-D15, M6 T45): its cover mosaic, Play and Shuffle, the rows as
  /// the Local lists draw them, and Save as playlist. A mix is at most 100 tracks, so
  /// every page loads at once (the table sorts and filters over the whole list). `id`
  /// is the mix's own id (`recent`, `genre:jazz`, `artist:<id>`).
  let {
    id,
    nav,
    player,
    favorites,
    toasts,
    playlistActions,
  }: {
    id: string;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    toasts: Toasts;
    /// "Add to playlist" for a track, and Save as playlist for the whole mix (V2-D21).
    playlistActions?: PlaylistActions;
  } = $props();

  let mix = $state<LocalMixShelf | null>(null);
  /// The mix is not a mix any more (a shelf under its minimum, an artist with too few
  /// tracks): a short state, not an error.
  let gone = $state(false);
  let loading = $state(true);

  // The page is keyed by the mix's id (RoutedPage), so the id never changes under it.
  // svelte-ignore state_referenced_locally
  const mixId = id;
  const list = createPagedList<TrackSummary>(async (offset, limit) => {
    const page = await api.localMix(mixId, { offset, limit });
    mix = page.mix;
    return page.items;
  });

  const rows = $derived<TrackRow[]>([...list.items]);
  const view = createTrackView(
    () => rows,
    async () => {
      await list.ensureAll();
      if (list.error !== "") throw new Error(libraryErrorMessage(list.error));
    },
    { memoryKey: `local-mix:${mixId}` },
  );

  const title = $derived(mix ? mixTitle(mix) : "");
  const origin = $derived(mix ? mixOrigin(mix) : null);

  async function load() {
    loading = true;
    gone = false;
    list.reset();
    try {
      await list.ensureAll();
    } finally {
      loading = false;
    }
    if (isMixGone(list.error) || (list.error === "" && mix !== null && mix.track_count === 0)) {
      gone = true;
      // The shelves Home holds are out of date: ask again on the next look.
      invalidate(LOCAL_MIXES_KEY);
    }
  }

  $effect(() => {
    untrack(() => {
      void load();
    });
  });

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

  /// The create dialog opens with the mix's name filled in and the rows, in the mix's
  /// own order (not the table's sort), as the playlist's snapshots.
  function saveAsPlaylist() {
    if (!playlistActions || rows.length === 0) return;
    playlistActions.openCreateOxitide(rows, { name: title });
  }
</script>

{#if loading}
  <Loading />
{:else if gone}
  <div class="view-fill">
    <EmptyState
      message={t("local.mix.gone")}
      action={{ label: t("local.mix.backHome"), run: () => nav.goto({ name: "home" }) }}
    />
  </div>
{:else if list.error !== "" && mix === null}
  <ErrorState message={libraryErrorMessage(list.error)} onRetry={load} />
{:else if mix}
  <div class="view-fill mix-page">
    <DetailHeader
      kicker={t("route.mix")}
      {title}
      stats={t("common.trackCount", { count: mix.track_count })}
      onPlay={() => playAll(false)}
      onShuffle={() => playAll(true)}
      disabled={view.items.length === 0 && list.done}
    >
      {#snippet cover()}
        <MixMosaic covers={mix?.covers ?? []} size={480} label={t("detail.coverAlt", { title })} />
      {/snippet}
      {#snippet actions()}
        {#if playlistActions}
          <DetailAction
            icon="list-plus"
            label={t("local.mix.saveAsPlaylist")}
            title={t("local.mix.saveAsPlaylist")}
            disabled={rows.length === 0}
            onclick={saveAsPlaylist}
          />
        {/if}
      {/snippet}
    </DetailHeader>
    <TrackTable
      {view}
      {nav}
      {favorites}
      {toasts}
      kind="library"
      onPlay={playFrom}
      onAddToPlaylist={playlistActions ? (track) => playlistActions.openPicker([track]) : undefined}
      onAddManyToPlaylist={playlistActions ? (picked) => playlistActions.openPicker(picked) : undefined}
      playingTrackId={player.state.current?.track_id ?? null}
      playbackRunning={player.state.playing}
    />
    {#if list.error !== ""}
      <ErrorState message={libraryErrorMessage(list.error)} onRetry={load} />
    {/if}
  </div>
{/if}

<style>
  .mix-page {
    container-type: inline-size;
  }
</style>
