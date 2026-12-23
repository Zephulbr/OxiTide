<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Album as AlbumT } from "../lib/api";
  import { artRefFromLegacy, tidalArtistLinks, tidalDtoRef, tidalId, type AlbumRef } from "../lib/refs";
  import { rowToQueueItem, trackRows, type TrackRow } from "../lib/rows";
  import ArtistLinks from "../lib/components/ArtistLinks.svelte";
  import Cover from "../lib/components/Cover.svelte";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import { toggledFx, type HeartFx } from "../lib/components/FavoriteHeart.svelte";
  import { later } from "../lib/later.svelte";
  import DetailHeader from "../lib/components/DetailHeader.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import { volumeSections } from "../lib/albumVolumes";
  import { copyText } from "../lib/clipboard";
  import { formatReleaseDate, formatTotalDuration } from "../lib/format";
  import { isRecordRelease } from "../lib/media";
  import { perf } from "../lib/perf.svelte";
  import { makeSyntheticAlbum } from "../lib/perfFixture";
  import { perfHooks } from "../lib/perfHooks";
  import { createTrackView } from "../lib/trackView.svelte";
  import { playSource, type PlayFrom } from "../lib/playSource.svelte";
  import { trackFlags } from "../lib/trackFlags.svelte";
  import { shareUrl } from "../lib/share";
  import { load as loadCached, peek } from "../lib/viewCache";
  import { albumSource } from "../lib/viewData";
  import type { Favorites } from "../lib/favorites.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import { t } from "../lib/i18n.svelte";
  let {
    id,
    nav,
    player,
    favorites,
    playlistActions,
    toasts,
  }: { id: AlbumRef; nav: Nav; player: Player; favorites: Favorites; playlistActions: PlaylistActions; toasts: Toasts } = $props();

  /// TIDAL's numeric id behind the route's ref; a ref from another source has
  /// no TIDAL catalogue entry, so the page keeps its "not found" state.
  const albumId = untrack(() => tidalId(id));

  /// The Favorite action's last toggle (FavoriteHeart pops or breaks it).
  let heartFx = $state<HeartFx | null>(null);
  // A cached visit renders on the first frame (lib/viewCache.ts).
  // svelte-ignore state_referenced_locally
  const source = albumId === null ? null : albumSource(albumId);
  const cached = source === null ? undefined : peek(source);
  let album = $state<AlbumT | null>(cached?.[0] ?? null);
  let tracks = $state<TrackRow[]>(cached ? trackRows(cached[1]) : []);
  let loading = $state(source !== null && cached === undefined);
  let error = $state("");

  // svelte-ignore state_referenced_locally
  const view = createTrackView(() => tracks, undefined, { memoryKey: `album:${albumId ?? id}` });

  /// The player bar's "From album" line for plays started here.
  const origin = $derived<PlayFrom | null>(
    album ? { kind: "album", name: album.title, route: { name: "album", id } } : null,
  );

  // "FEB 11, 2014 · 12 TRACKS (43:21)" — release date (when known), then album
  // totals with loaded-item fallback. The stats line is the only place the
  // release date shows; copyright/UPC were dropped as noise.
  const stats = $derived.by(() => {
    if (!album) return "";
    const count = album.numberOfTracks || tracks.length;
    const seconds = album.duration || tracks.reduce((sum, t) => sum + t.duration_secs, 0);
    const label = `${count} ${count === 1 ? "TRACK" : "TRACKS"}`;
    const totals = seconds > 0 ? `${label} (${formatTotalDuration(seconds)})` : label;
    const released = formatReleaseDate(album.releaseDate);
    return released ? `${released} · ${totals}` : totals;
  });
  const volumes = $derived(volumeSections(tracks));
  const albumArtists = $derived(album ? tidalArtistLinks(album.artists) : []);

  async function load() {
    if (source === null) {
      loading = false;
      return;
    }
    if (peek(source) === undefined) loading = true;
    error = "";
    try {
      await loadCached(source, ([loadedAlbum, loadedTracks]) => {
        album = loadedAlbum;
        tracks = trackRows(loadedTracks);
      });
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    // Untracked: a cached load applies synchronously, and its reads must not
    // make this mount effect re-run on its own writes (an endless loop).
    untrack(load);
  });

  $effect(() => {
    if (!perf.active) return;
    perfHooks.measureAlbumOpen = (count: number) => {
      const started = performance.now();
      const data = makeSyntheticAlbum(count);
      album = data.album;
      tracks = trackRows(data.tracks);
      error = "";
      loading = false;
      requestAnimationFrame(() =>
        perf.recordInteraction("album", performance.now() - started),
      );
    };
    return () => {
      delete perfHooks.measureAlbumOpen;
    };
  });

  async function playFrom(index: number) {
    const prepared = await trackFlags.filterPlayable(view.items, index);
    if (!prepared) {
      toasts.show(t("queue.dropHidden"), { severity: "info" });
      return;
    }
    playSource.set(origin, prepared.items.map((t) => t.track));
    void api.playTracks(prepared.items.map(rowToQueueItem), prepared.start);
  }

  async function playAll() {
    if (view.items.length === 0) return;
    const prepared = await trackFlags.filterPlayable(view.items, 0);
    if (!prepared) {
      toasts.show(t("queue.dropHidden"), { severity: "info" });
      return;
    }
    playSource.set(origin, prepared.items.map((t) => t.track));
    void api.playTracks(prepared.items.map(rowToQueueItem), prepared.start);
  }

  async function shuffleAll() {
    if (view.items.length === 0) return;
    const prepared = await trackFlags.filterPlayable(view.items, 0);
    if (!prepared) {
      toasts.show(t("queue.dropHidden"), { severity: "info" });
      return;
    }
    playSource.set(origin, prepared.items.map((t) => t.track));
    void api.playTracks(prepared.items.map(rowToQueueItem), 0, true);
  }

  async function share() {
    if (albumId === null) return;
    const copied = await copyText(shareUrl("album", albumId));
    toasts.show(copied ? t("card.linkCopied") : t("card.linkCopyFailed"), {
      severity: copied ? "success" : "error",
    });
  }
</script>

{#if loading}
  <Loading />
{:else if error}
  <ErrorState message={error} onRetry={load} />
{:else if album}
  {@const albumRef = tidalDtoRef(album.id)}
  {@const data = album}
  <div class="view-fill">
    <DetailHeader
      kicker="Album"
      title={data.title}
      {stats}
      onPlay={playAll}
      onShuffle={shuffleAll}
      disabled={view.items.length === 0}
      drag={() => ({ kind: "collection", target: { kind: "album", id: albumRef, title: data.title }, cover: artRefFromLegacy(data.cover) })}
    >
      {#snippet byline()}
        <ArtistLinks artists={albumArtists} onOpen={(ref) => nav.goto({ name: "artist", id: ref })} />
      {/snippet}
      {#snippet cover()}
        <Cover
          uuid={data.cover}
          size={640}
          radius={isRecordRelease(data.type) ? 0 : 12}
          alt={t("detail.coverAlt", { title: data.title })}
        />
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
        <DetailAction
          icon={later.has("album", data.id) ? "bookmark-minus" : "bookmark"}
          label={later.has("album", data.id) ? t("detail.saved") : t("detail.save")}
          active={later.has("album", data.id)}
          title={later.has("album", data.id) ? t("menu.laterRemove") : t("menu.laterAdd")}
          onclick={() => void later.toggle("album", data.id)}
        />
        <DetailAction
          icon="list-plus"
          label={t("detail.add")}
          title={t("album.addToPlaylist")}
          onclick={() => playlistActions.openPicker(tracks)}
        />
        <DetailAction icon="share-2" label={t("detail.share")} title={t("menu.copyLink")} onclick={share} />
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
      playingTrackId={player.state.current?.track_id ?? null}
      playbackRunning={player.state.playing}
      onAddToPlaylist={(t) => playlistActions.openPicker([t])}
      onAddManyToPlaylist={(ts) => playlistActions.openPicker(ts)}
    />
  </div>
{:else}
  <EmptyState message={t("album.notFound")} />
{/if}
