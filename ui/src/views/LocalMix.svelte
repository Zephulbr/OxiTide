<script lang="ts">
  import { untrack } from "svelte";
  import {
    api,
    LOCAL_ANALYSIS_CHANGED_EVENT,
    LOCAL_MIXES_CHANGED_EVENT,
    type LocalMixEmptyReason,
    type LocalMixOrder,
    type LocalMixPage,
    type LocalMixShelf,
    type TrackSummary,
  } from "../lib/api";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import DetailHeader from "../lib/components/DetailHeader.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import MixMosaic from "../lib/components/MixMosaic.svelte";
  import Segmented from "../lib/components/settings/Segmented.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import type { Favorites } from "../lib/favorites.svelte";
  import { follow } from "../lib/follow";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { libraryErrorMessage } from "../lib/localLibrary";
  import { isMixGone, mixOrigin, openAnalysisSetting } from "../lib/localMixes";
  import { playLocalRows } from "../lib/localPlayback";
  import { hasMixOrders, mixOrderFor, rememberMixOrder } from "../lib/mixOrder";
  import { mixTitle } from "../lib/mixTitle";
  import type { Nav } from "../lib/nav.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { TrackRow } from "../lib/rows";
  import { createThrottledRead } from "../lib/throttledRead";
  import type { Toasts } from "../lib/toasts.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { invalidateLocalMixes } from "../lib/viewData";
  import { t, type MessageKey } from "../lib/i18n.svelte";

  /// One of Local's mixes (V2-D15, M6 T45): its cover mosaic, Play and Shuffle, the rows as
  /// the Local lists draw them, and Save as playlist. A mix is at most 100 tracks, so
  /// every page loads at once (the table sorts and filters over the whole list). `id`
  /// is the mix's own id (`recent`, `genre:jazz`, `artist:<id>`, `similar:<track id>`,
  /// `flow:calm`). A mix that is not made in flow order can be shown in it (T48).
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
  /// Why a *Similar vibe* mix has no tracks: its own short state, with its header.
  let reason = $state<LocalMixEmptyReason | null>(null);
  /// The mix is not a mix any more (a shelf under its minimum, an artist with too few
  /// tracks): a short state, not an error.
  let gone = $state(false);
  let loading = $state(true);

  // The page is keyed by the mix's id (RoutedPage), so the id never changes under it.
  // svelte-ignore state_referenced_locally
  const mixId = id;

  /// The header and the empty state, as a page of the mix answers them.
  function show(page: LocalMixPage) {
    mix = page.mix;
    reason = page.reason;
  }

  /// The mix's rows in one order.
  function pager(order: LocalMixOrder, answered: (page: LocalMixPage) => void = show) {
    return createPagedList<TrackSummary>(async (offset, limit) => {
      const range = { offset, limit };
      const page = await (order === "flow" ? api.localMix(mixId, range, order) : api.localMix(mixId, range));
      answered(page);
      return page.items;
    });
  }

  /// The order the control shows, and the one the rows are in: they differ while the other
  /// order loads, so the table keeps its rows instead of blanking.
  let order = $state<LocalMixOrder>(mixOrderFor(mixId));
  // svelte-ignore state_referenced_locally
  let listOrder = order;
  // svelte-ignore state_referenced_locally
  let list = $state.raw(pager(order));
  /// The change of order in flight; Play, Shuffle and Save wait for it, so they never take
  /// the order just left. `switches` numbers the changes: only the latest one lands.
  let switching: Promise<void> = Promise.resolve();
  let switches = 0;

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
    if (isMixGone(list.error) || (list.error === "" && mix !== null && mix.track_count === 0 && reason === null)) {
      showGone();
    }
  }

  function showGone() {
    gone = true;
    // The shelves Home holds are out of date: ask again on the next look.
    invalidateLocalMixes();
  }

  function setOrder(next: LocalMixOrder) {
    if (next === order) return;
    order = next;
    const mine = ++switches;
    // Back to the order the rows are still in: nothing to load.
    if (next === listOrder) {
      rememberMixOrder(mixId, next);
      switching = Promise.resolve();
      return;
    }
    const fresh = pager(next);
    switching = fresh.ensureAll().then(() => {
      // Changed again while it loaded.
      if (mine !== switches) return;
      if (isMixGone(fresh.error)) {
        showGone();
      } else if (fresh.error !== "") {
        order = listOrder;
        toasts.show(libraryErrorMessage(fresh.error), { severity: "error" });
      } else {
        list = fresh;
        listOrder = next;
        rememberMixOrder(mixId, next);
        // A column sort would hide the order just asked for.
        view.clearSort();
      }
    });
  }

  const orders = $derived<{ value: LocalMixOrder; label: string }[]>([
    { value: "mix", label: t("local.mix.order.mix") },
    { value: "flow", label: t("local.mix.order.flow") },
  ]);

  const EMPTY_MESSAGES: Record<LocalMixEmptyReason, MessageKey> = {
    seed_not_analysed: "local.mix.empty.seedNotAnalysed",
    analysis_off: "local.mix.empty.analysisOff",
    too_few: "local.mix.empty.tooFew",
  };

  $effect(() => {
    untrack(() => {
      void load();
    });
  });

  /// An empty sound mix waits for the analysis. It reads itself again as that goes on and
  /// stops for good once it has rows: a filled page is never reordered under the user.
  const waiting = $derived(!loading && !gone && mix !== null && reason !== null && !hasMixOrders(mix.kind));
  const REREAD_MS = 5000;

  /// The waiting page's own read. Nothing changes on screen until the whole answer is in,
  /// so the empty state never gives way to a half-loaded table.
  async function reread(wanted: () => boolean) {
    let answer: LocalMixPage | undefined;
    let landed = false;
    const fresh = pager(listOrder, (page) => {
      if (landed) show(page);
      else answer = page;
    });
    await fresh.ensureAll();
    if (!wanted()) return;
    if (isMixGone(fresh.error)) {
      showGone();
      return;
    }
    // Any other failure leaves the empty state; the next event asks again.
    if (fresh.error !== "" || answer === undefined) return;
    landed = true;
    list = fresh;
    show(answer);
  }

  $effect(() => {
    if (!waiting) return;
    let wanted = true;
    // Both events share the 5 s limit: a re-read that fills nothing can itself move the
    // shelves, whose event must not ask again at once.
    const reads = createThrottledRead(() => reread(() => wanted), REREAD_MS);
    const request = () => reads.request();
    const follows = [follow(LOCAL_ANALYSIS_CHANGED_EVENT, request), follow(LOCAL_MIXES_CHANGED_EVENT, request)];
    // An analysis that ended while the page loaded sends no further event: read once more
    // as soon as the listeners are in place.
    void Promise.all(follows.map((each) => each.listening)).then(() => {
      if (wanted) request();
    });
    return () => {
      wanted = false;
      reads.dispose();
      follows.forEach((each) => each.stop());
    };
  });

  async function playFrom(index: number) {
    // A row plays in the order it was clicked in, even while the other order loads.
    const clicked = view.items[index];
    await list.ensureAll();
    if (list.error !== "") return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    playLocalRows(origin, view.items, start, toasts);
  }

  async function playAll(shuffle: boolean) {
    await switching;
    await list.ensureAll();
    if (list.error !== "") return;
    playLocalRows(origin, view.items, 0, toasts, shuffle);
  }

  /// The create dialog opens with the mix's name filled in and the rows, in the order the
  /// mix is shown in (not the table's sort), as the playlist's snapshots.
  async function saveAsPlaylist() {
    await switching;
    if (!playlistActions || rows.length === 0) return;
    playlistActions.openCreateOxitide(rows, { name: title });
  }
</script>

{#snippet header(shown: LocalMixShelf)}
  <DetailHeader
    kicker={t("route.mix")}
    {title}
    stats={reason === null ? t("common.trackCount", { count: shown.track_count }) : ""}
    onPlay={() => playAll(false)}
    onShuffle={() => playAll(true)}
    disabled={view.items.length === 0 && list.done}
  >
    {#snippet cover()}
      <MixMosaic covers={shown.covers} size={480} label={t("detail.coverAlt", { title })} />
    {/snippet}
    {#snippet actions()}
      {#if reason === null && hasMixOrders(shown.kind)}
        <Segmented value={order} options={orders} label={t("local.mix.order.label")} onchange={setOrder} />
      {/if}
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
{/snippet}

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
{:else if mix && reason !== null}
  <div class="view-fill mix-page">
    {@render header(mix)}
    <EmptyState
      message={t(EMPTY_MESSAGES[reason])}
      action={reason === "analysis_off"
        ? { label: t("local.mix.openAnalysis"), run: () => openAnalysisSetting(nav) }
        : undefined}
    />
  </div>
{:else if mix}
  <div class="view-fill mix-page">
    {@render header(mix)}
    <TrackTable
      {view}
      {nav}
      {favorites}
      {toasts}
      fill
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
