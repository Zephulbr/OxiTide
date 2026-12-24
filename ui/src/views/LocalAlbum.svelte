<script lang="ts">
  import { untrack } from "svelte";
  import { api, type AlbumDetail } from "../lib/api";
  import { volumeSections } from "../lib/albumVolumes";
  import { formatTotalDuration } from "../lib/format";
  import ArtistLinks from "../lib/components/ArtistLinks.svelte";
  import Cover from "../lib/components/Cover.svelte";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import DetailHeader from "../lib/components/DetailHeader.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import { toggledFx, type HeartFx } from "../lib/components/FavoriteHeart.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import { libraryErrorMessage } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import type { Nav } from "../lib/nav.svelte";
  import { perf } from "../lib/perf.svelte";
  import { perfHooks } from "../lib/perfHooks";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { PlayFrom } from "../lib/playSource.svelte";
  import type { AlbumRef } from "../lib/refs";
  import type { TrackRow } from "../lib/rows";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { createTrackView } from "../lib/trackView.svelte";
  import { t } from "../lib/i18n.svelte";

  /// A Local album's page: its header, its tracks in album order, and the
  /// actions that work for a library item (play, shuffle, the heart). Radio,
  /// Save for Later, sharing and the TIDAL playlist picker are TIDAL's.
  let {
    id,
    nav,
    player,
    favorites,
    toasts,
    playlistActions,
  }: {
    id: AlbumRef;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    toasts: Toasts;
    /// "Add to playlist" for a track: an OxiTide playlist takes it (V2-D21).
    playlistActions?: PlaylistActions;
  } = $props();

  let detail = $state<AlbumDetail | null>(null);
  let loading = $state(true);
  let error = $state("");
  let heartFx = $state<HeartFx | null>(null);

  const rows = $derived<TrackRow[]>(detail ? [...detail.tracks] : []);
  // svelte-ignore state_referenced_locally
  const view = createTrackView(() => rows, undefined, { memoryKey: `local-album:${id}` });
  /// A multi-disc album reads as TIDAL's does: one section per disc.
  const volumes = $derived(volumeSections(rows));
  /// TIDAL's stats line: the year (when tagged), then the track count and the album's length.
  const stats = $derived.by(() => {
    if (!detail) return "";
    const count = t("common.trackCount", { count: detail.tracks.length });
    const seconds = detail.tracks.reduce((sum, track) => sum + track.duration_secs, 0);
    const totals = seconds > 0 ? `${count} (${formatTotalDuration(seconds)})` : count;
    return detail.album.year ? `${detail.album.year} · ${totals}` : totals;
  });
  const origin = $derived<PlayFrom | null>(
    detail ? { kind: "album", name: detail.album.title, route: { name: "album", id } } : null,
  );

  async function load() {
    loading = true;
    error = "";
    try {
      detail = await api.libraryAlbum(id);
    } catch (e) {
      error = String(e);
      detail = null;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    untrack(() => {
      void load();
    });
  });

  // After the tag editor saved files the page follows them: an album the edit moved to another
  // ref (its title or album artist changed) is opened under the new ref, any other is read again
  // without the loading state, so the table does not flash.
  $effect(() =>
    tagEditor.onSaved((report) => {
      const moved = report.album_moves.find((move) => move.from === id);
      if (moved) {
        nav.goto({ name: "album", id: moved.to });
        return;
      }
      void api.libraryAlbum(id).then(
        (fresh) => (detail = fresh),
        () => {},
      );
    }),
  );

  $effect(() => {
    if (!perf.active) return;
    perfHooks.shownAlbum = () => (detail !== null && detail.tracks.length > 0 ? id : null);
    return () => {
      delete perfHooks.shownAlbum;
    };
  });

  function playFrom(index: number) {
    playLocalRows(origin, view.items, index, toasts);
  }

  function playAll(shuffle: boolean) {
    playLocalRows(origin, view.items, 0, toasts, shuffle);
  }
</script>

{#if loading}
  <Loading />
{:else if error}
  <ErrorState message={libraryErrorMessage(error)} onRetry={load} />
{:else if detail}
  {@const data = detail}
  {@const albumRef = data.album.album}
  <div class="view-fill">
    <DetailHeader
      kicker={t("route.album")}
      title={data.album.title}
      {stats}
      onPlay={() => playAll(false)}
      onShuffle={() => playAll(true)}
      disabled={view.items.length === 0}
      drag={() => ({
        kind: "collection",
        target: { kind: "album", id: albumRef, title: data.album.title },
        cover: data.album.art ?? null,
      })}
    >
      {#snippet byline()}
        <ArtistLinks artists={data.album.artists ?? []} onOpen={(ref) => nav.goto({ name: "artist", id: ref })} />
      {/snippet}
      {#snippet cover()}
        <Cover uuid={data.album.art} size={640} radius={12} alt={t("detail.coverAlt", { title: data.album.title })} />
      {/snippet}
      {#snippet actions()}
        <DetailAction
          icon="heart"
          label={favorites.hasAlbum(albumRef) ? t("detail.favorited") : t("menu.favorite")}
          active={favorites.hasAlbum(albumRef)}
          title={favorites.hasAlbum(albumRef) ? t("album.unfavorite") : t("album.favorite")}
          {heartFx}
          onclick={() => {
            heartFx = toggledFx(heartFx, favorites.hasAlbum(albumRef));
            void favorites.toggleAlbum(albumRef);
          }}
        />
        {#if playlistActions}
          <DetailAction
            icon="list-plus"
            label={t("detail.add")}
            title={t("album.addToPlaylist")}
            disabled={rows.length === 0}
            onclick={() => playlistActions.openPicker(rows)}
          />
        {/if}
        <DetailAction
          icon="pencil"
          label={t("detail.edit")}
          title={t("menu.editAlbumTags")}
          disabled={data.tracks.length === 0}
          onclick={() => void tagEditor.open(data.tracks.map((track) => track.track), { kind: "album" })}
        />
      {/snippet}
    </DetailHeader>
    <TrackTable
      {view}
      {nav}
      {favorites}
      {toasts}
      fill
      showAlbum={false}
      kind="album"
      sections={volumes ?? undefined}
      onPlay={playFrom}
      onAddToPlaylist={playlistActions ? (track) => playlistActions.openPicker([track]) : undefined}
      onAddManyToPlaylist={playlistActions ? (picked) => playlistActions.openPicker(picked) : undefined}
      playingTrackId={player.state.current?.track_id ?? null}
      playbackRunning={player.state.playing}
    />
  </div>
{:else}
  <EmptyState message={t("local.error.notFound")} />
{/if}
