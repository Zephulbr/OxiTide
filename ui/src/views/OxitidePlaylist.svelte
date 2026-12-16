<script lang="ts">
  import { untrack } from "svelte";
  import { api, OXITIDE_PLAYLIST_NAME_MAX, type OxitidePlaylist as PlaylistDto, type OxitidePlaylistEntry } from "../lib/api";
  import ConfirmDialog from "../lib/components/ConfirmDialog.svelte";
  import DetailAction from "../lib/components/DetailAction.svelte";
  import DetailHeader from "../lib/components/DetailHeader.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import Modal from "../lib/components/Modal.svelte";
  import OxitidePlaylistCover from "../lib/components/OxitidePlaylistCover.svelte";
  import TrackSearch from "../lib/components/TrackSearch.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import { errorMessage } from "../lib/errors";
  import type { Favorites } from "../lib/favorites.svelte";
  import { formatTotalDuration } from "../lib/format";
  import { createPagedList } from "../lib/libraryPager.svelte";
  import { playableFrom } from "../lib/localLibrary";
  import { getM3u8Transfer } from "../lib/m3u8Transfer.svelte";
  import { menu, type MenuItem } from "../lib/menu.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import { availabilityOf, entryRow, loadPlaylistItems, planMoves, type EntryFacts } from "../lib/oxitidePlaylistRows";
  import { oxitidePlaylists } from "../lib/oxitidePlaylists.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import { playSource, type PlayFrom } from "../lib/playSource.svelte";
  import type { PlaylistRef, TrackRef } from "../lib/refs";
  import { rowToQueueItem, type TrackRow } from "../lib/rows";
  import { sidebarLayout } from "../lib/sidebarLayout.svelte";
  import { sources } from "../lib/sources.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { trackFlags } from "../lib/trackFlags.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { t } from "../lib/i18n.svelte";

  /// An OxiTide playlist's page (V2-D21): rows come from each entry's snapshot, so
  /// they show at once and with their source off. What the sources say about them
  /// (`get_track_summaries`) arrives afterwards, per source, and dims the rows that
  /// cannot play, which every play path then skips. The order on screen follows the
  /// backend: a move or removal reloads the list from its answer.
  let {
    nav,
    id,
    player,
    favorites,
    playlistActions,
    toasts,
  }: {
    nav: Nav;
    id: PlaylistRef;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    toasts: Toasts;
  } = $props();

  /// The sidebar's arrangement, which holds the playlists' pins.
  const sidebar = sidebarLayout();

  /// The header's playlist before the store has answered: the first page carries it.
  let head = $state<PlaylistDto | null>(null);
  const playlist = $derived(oxitidePlaylists.get(id) ?? head);

  function makeList() {
    return createPagedList<OxitidePlaylistEntry>(async (offset, limit) => {
      const page = await loadPlaylistItems(id, offset, limit);
      head = page.playlist;
      // The rows do not wait for this: it dims some of them when it answers.
      void resolveAvailability(page.items);
      return page;
    });
  }
  // The route's page is keyed by its id, so `id` is fixed for this instance.
  // svelte-ignore state_referenced_locally
  let list = $state.raw(makeList());

  /// What the sources said about each track: only the answers that came. A track not
  /// in it is available as its snapshot says, so a slow or signed-out source never
  /// holds a row back. Every ref is asked once; one a source could not answer is
  /// asked again when a source settles.
  let known = $state.raw<ReadonlyMap<TrackRef, EntryFacts>>(new Map());
  const asked = new Set<TrackRef>();
  async function resolveAvailability(entries: readonly OxitidePlaylistEntry[]) {
    const fresh = [...new Set(entries.map((entry) => entry.track))].filter((ref) => !asked.has(ref));
    if (fresh.length === 0) return;
    for (const ref of fresh) asked.add(ref);
    const answers = await availabilityOf(fresh, (key) => sources.get(key)?.state);
    if (answers.size > 0) known = new Map([...known, ...answers]);
  }
  $effect(() => {
    void sources.settled;
    untrack(() => {
      for (const entry of list.items) if (!known.has(entry.track)) asked.delete(entry.track);
      void resolveAvailability(list.items);
    });
  });

  /// One row per entry, converted when its page arrives and kept for the entry's
  /// life, so a selection survives a page appending and a repeated track is its
  /// own row (selection and drag are keyed by row object). A row is replaced only
  /// when its source's answer (availability, format, tier) changes.
  const rowCache = new WeakMap<OxitidePlaylistEntry, TrackRow>();
  function rowOf(entry: OxitidePlaylistEntry): TrackRow {
    const facts = known.get(entry.track);
    const cached = rowCache.get(entry);
    if (
      cached !== undefined &&
      cached.available === (facts?.available ?? true) &&
      cached.format === facts?.format &&
      cached.quality === facts?.quality
    ) {
      return cached;
    }
    const row = entryRow(entry, facts);
    rowCache.set(entry, row);
    return row;
  }
  const rows = $derived<TrackRow[]>(list.items.map(rowOf));
  const coverArts = $derived(rows.slice(0, 40).map((row) => row.art));
  const view = createTrackView(
    () => rows,
    async () => {
      await list.ensureAll();
      if (list.error !== "") throw new Error(list.error);
    },
    { memoryKey: untrack(() => `oxitide-playlist:${id}`) },
  );

  const origin = $derived<PlayFrom>({
    kind: "playlist",
    name: playlist?.name ?? "",
    route: { name: "playlist", id },
  });

  /// M3U8 export (V2-D22); absent outside the app (a component under test).
  const m3u8 = getM3u8Transfer();

  let busy = $state(false);
  let renaming = $state(false);
  let renameName = $state("");
  let renameDescription = $state("");
  let confirmingDelete = $state(false);

  const unavailable = $derived(rows.filter((row) => !row.available).length);
  /// "12 tracks · 48:10 · Unavailable: 2": one message; the length shows once the whole
  /// list has loaded.
  const stats = $derived.by(() => {
    if (!playlist) return "";
    const seconds = list.done ? rows.reduce((sum, row) => sum + row.duration_secs, 0) : 0;
    return t("oxitide.stats", {
      count: list.total || playlist.count,
      timed: seconds > 0 ? "yes" : "no",
      time: formatTotalDuration(seconds),
      lossy: unavailable > 0 ? "yes" : "no",
      lost: unavailable,
    });
  });

  let started = false;
  $effect(() => {
    untrack(() => {
      if (started) return;
      started = true;
      // The first page, then the rest in the background: editing waits for the whole list.
      void list.loadMore().then(() => list.ensureAll());
    });
  });

  /// Reads the list again and swaps it in when it has answered, so the table never
  /// blanks or jumps to the top. It asks for as many rows as were showing.
  let reloading = false;
  let reloadAgain = false;
  async function reload() {
    if (reloading) {
      reloadAgain = true;
      return;
    }
    reloading = true;
    try {
      const fresh = makeList();
      const wanted = Math.max(list.items.length, 1);
      await fresh.loadMore();
      while (fresh.error === "" && !fresh.done && fresh.items.length < wanted) await fresh.loadMore();
      if (fresh.error === "" || list.items.length === 0) list = fresh;
      void list.ensureAll();
    } finally {
      reloading = false;
      if (reloadAgain) {
        reloadAgain = false;
        void reload();
      }
    }
  }

  // A write from anywhere else (the picker, a drop, "forget missing") reloads the
  // open page. This page's own writes reload once at their end instead.
  let seen = untrack(() => oxitidePlaylists.change.seq);
  $effect(() => {
    const change = oxitidePlaylists.change;
    if (change.seq === seen) return;
    seen = change.seq;
    if (change.ref !== null && change.ref !== id) return;
    untrack(() => {
      if (!busy) void reload();
    });
  });

  // ---- Play -----------------------------------------------------------------

  /// Plays `shown` from `index`: rows whose source cannot play are left out (T31's
  /// rule), then the content filters apply as they do for TIDAL's lists.
  async function playRows(shown: TrackRow[], index: number, shuffle: boolean) {
    const from = playableFrom(shown, index);
    if (from.rows.length === 0) {
      toasts.show(t("oxitide.playable.none"), { severity: "info" });
      return;
    }
    const prepared = await trackFlags.filterPlayable(from.rows, from.start);
    if (!prepared) {
      toasts.show(t("queue.dropHidden"), { severity: "info" });
      return;
    }
    playSource.set(origin, prepared.items.map((row) => row.track));
    void api.playTracks(prepared.items.map(rowToQueueItem), shuffle ? 0 : prepared.start, shuffle);
  }

  async function playFrom(index: number) {
    const clicked = view.items[index];
    await list.ensureAll();
    if (list.error !== "") return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    await playRows(view.items, start, false);
  }

  async function playAll(shuffle: boolean) {
    await list.ensureAll();
    if (list.error !== "") return;
    await playRows(view.items, 0, shuffle);
  }

  // ---- Edit -----------------------------------------------------------------

  /// Remove the entries at source indices; the backend takes their positions as
  /// the page last showed them.
  async function removeSources(indices: number[]) {
    const positions = indices.flatMap((index) => {
      const entry = list.items[index];
      return entry ? [entry.position] : [];
    });
    if (busy || positions.length === 0) return;
    busy = true;
    try {
      const updated = await api.oxitidePlaylistRemove(id, positions);
      oxitidePlaylists.apply(updated);
      toasts.show(
        positions.length === 1 ? t("playlist.removedOne") : t("playlist.removedMany", { count: positions.length }),
        { severity: "success" },
      );
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    } finally {
      busy = false;
      await reload();
    }
  }

  function removeAt(index: number) {
    const sourceIndex = view.sourceIndex(index);
    if (sourceIndex >= 0) void removeSources([sourceIndex]);
  }

  function removeMany(indices: number[]) {
    const sources = [...new Set(indices.map((index) => view.sourceIndex(index)))].filter((at) => at >= 0);
    void removeSources(sources);
  }

  /// Runs a reorder one `oxitide_playlist_move` at a time, in order (the backend
  /// moves one entry per call), and reloads from the backend when done. The first
  /// failure stops it; what already moved stays moved, and the reload shows it.
  async function runMoves(steps: { from: number; to: number }[]) {
    if (busy || steps.length === 0) return;
    busy = true;
    try {
      for (const step of steps) {
        oxitidePlaylists.apply(await api.oxitidePlaylistMove(id, step.from, step.to));
      }
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    } finally {
      busy = false;
      await reload();
    }
  }

  function moveTrack(from: number, to: number) {
    void runMoves([{ from, to }]);
  }

  function moveMany(from: number[], slot: number) {
    void runMoves(planMoves(list.items.length, from, slot));
  }

  function startRename() {
    renaming = true;
    renameName = playlist?.name ?? "";
    renameDescription = playlist?.description ?? "";
  }

  async function saveRename() {
    const name = renameName.trim();
    if (name === "" || busy) return;
    busy = true;
    try {
      oxitidePlaylists.apply(await api.oxitidePlaylistUpdate(id, name, renameDescription.trim()));
      renaming = false;
      toasts.show(t("collection.playlistRenamed"), { severity: "success" });
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    } finally {
      busy = false;
    }
  }

  async function confirmDelete() {
    confirmingDelete = false;
    try {
      // The backend takes a backup set first and deletes nothing when that fails.
      await api.oxitidePlaylistDelete(id);
      oxitidePlaylists.drop(id);
      sidebar.setPinned(id, false);
      toasts.show(t("playlist.deleted"), { severity: "success" });
      if (nav.canBack) nav.back();
      else nav.goto({ name: "explore" });
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
  }

  function openMore(event: MouseEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const pinned = sidebar.prefs.own.pinned.includes(id);
    const items: MenuItem[] = [
      // Pins it to the top of the sidebar's OxiTide playlists (SB-D11).
      {
        id: "pin",
        label: pinned ? t("nav.own.unpin") : t("nav.own.pin"),
        icon: pinned ? "pin-off" : "pin",
        run: () => sidebar.setPinned(id, !pinned),
      },
      ...(m3u8
        ? [
            {
              id: "export-m3u8",
              label: t("m3u8.export"),
              icon: "upload" as const,
              disabled: m3u8.busy,
              run: () => void m3u8.exportPlaylist(id),
            },
          ]
        : []),
      {
        id: "delete",
        label: t("playlist.delete"),
        icon: "trash-2",
        danger: true,
        divider: true,
        run: () => (confirmingDelete = true),
      },
    ];
    menu.show(rect.left, rect.bottom + 4, items, event.currentTarget as HTMLElement);
  }
</script>

{#if list.items.length === 0 && list.loading && playlist === null}
  <Loading />
{:else if list.error !== "" && list.items.length === 0}
  <ErrorState message={list.error} onRetry={() => void reload()} />
{:else if playlist === null}
  <Loading />
{:else}
  {@const data = playlist}
  <div class="view-fill">
    <DetailHeader
      kicker={t("route.playlist")}
      title={data.name}
      subtitle={data.description}
      {stats}
      onPlay={() => void playAll(false)}
      onShuffle={() => void playAll(true)}
      disabled={rows.length === 0}
      drag={() => ({
        kind: "collection",
        target: { kind: "playlist", id, title: data.name },
        cover: rows.find((row) => row.art)?.art ?? null,
      })}
    >
      {#snippet cover()}
        <OxitidePlaylistCover
          arts={coverArts}
          size={640}
          radius={12}
          alt={t("detail.coverAlt", { title: data.name })}
        />
      {/snippet}
      {#snippet tools()}
        <TrackSearch {view} />
      {/snippet}
      {#snippet actions()}
        <DetailAction icon="pencil" label={t("detail.edit")} title={t("playlist.edit")} onclick={startRename} />
        <DetailAction icon="ellipsis" label={t("detail.more")} title={t("detail.moreActions")} onclick={openMore} />
      {/snippet}
    </DetailHeader>
    {#if renaming}
      <Modal title={t("playlist.edit")} onclose={() => (renaming = false)}>
        <form
          class="rename-form"
          onsubmit={(event) => {
            event.preventDefault();
            void saveRename();
          }}
        >
          <label>
            <span>{t("common.name")}</span>
            <input
              class="search-input"
              bind:value={renameName}
              maxlength={OXITIDE_PLAYLIST_NAME_MAX}
              aria-label={t("playlist.nameLabel")}
            />
          </label>
          <label>
            <span>{t("common.description")}</span>
            <textarea bind:value={renameDescription} maxlength="2000" aria-label={t("picker.descriptionLabel")}></textarea>
          </label>
          <div class="rename-actions">
            <button type="button" class="ghost" onclick={() => (renaming = false)}>{t("common.cancel")}</button>
            <button type="submit" class="primary" disabled={busy || renameName.trim() === ""}>{t("common.save")}</button>
          </div>
        </form>
      </Modal>
    {/if}
    {#if list.done && rows.length === 0}
      <EmptyState message={t("oxitide.empty")} />
    {:else}
      <TrackTable
        {view}
        {nav}
        {favorites}
        {toasts}
        fill
        kind="oxitide-playlist"
        showFilter={false}
        onPlay={playFrom}
        onEndReached={() => {
          if (!list.loading && !list.done) void list.loadMore();
        }}
        onAddToPlaylist={(track) => playlistActions.openPicker([track])}
        onAddManyToPlaylist={(tracks) => playlistActions.openPicker(tracks)}
        sourcePlaylist={id}
        playingTrackId={player.state.current?.track_id ?? null}
        playbackRunning={player.state.playing}
        playlistActions={{
          onRemove: removeAt,
          onRemoveMany: removeMany,
          busy,
          disabled: !list.done,
          onDrop: moveTrack,
          onDropMany: moveMany,
        }}
      />
    {/if}
    {#if list.error !== "" && list.items.length > 0}
      <ErrorState message={list.error} onRetry={() => void list.loadMore()} />
    {/if}
  </div>
  {#if confirmingDelete}
    <ConfirmDialog
      title={t("collection.deletePlaylist")}
      message={t("oxitide.deleteMessage", { name: data.name })}
      confirmLabel={t("menu.delete")}
      onconfirm={() => void confirmDelete()}
      oncancel={() => (confirmingDelete = false)}
    />
  {/if}
{/if}

<style>
  .rename-form {
    display: grid;
    gap: 12px;
    min-width: min(420px, 76vw);
  }
  .rename-form label {
    display: grid;
    gap: 6px;
    font-size: 13px;
    color: var(--text-muted);
  }
  .rename-form textarea {
    min-height: 96px;
    resize: vertical;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
  }
  .rename-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .rename-actions button {
    height: 38px;
    padding: 0 18px;
    border-radius: var(--radius-control);
    font-weight: 600;
  }
  .rename-actions .ghost {
    background: var(--surface-2);
    border: 1px solid var(--line);
    color: var(--text-muted);
  }
  .rename-actions .ghost:hover {
    color: var(--text);
  }
  .rename-actions .primary {
    background: var(--accent);
    color: var(--on-accent);
  }
  .rename-actions .primary:disabled {
    opacity: 0.5;
  }
</style>
