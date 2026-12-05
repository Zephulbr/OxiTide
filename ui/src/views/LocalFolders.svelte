<script lang="ts">
  import { untrack } from "svelte";
  import { api, type FolderEntry } from "../lib/api";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import TrackTable from "../lib/components/TrackTable.svelte";
  import { errorMessage } from "../lib/errors";
  import type { Favorites } from "../lib/favorites.svelte";
  import { endReached } from "../lib/endReached";
  import { LIBRARY_PAGE, createPagedList } from "../lib/libraryPager.svelte";
  import { LOCAL_SOURCE, libraryErrorMessage, memoizedBy, playableFrom } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import type { Nav } from "../lib/nav.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { PlayFrom } from "../lib/playSource.svelte";
  import { rowToQueueItem, type TrackRow } from "../lib/rows";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import type { Toasts } from "../lib/toasts.svelte";
  import { createTrackView, visibleIndexOf } from "../lib/trackView.svelte";
  import { t } from "../lib/i18n.svelte";

  type SubFolder = Extract<FolderEntry, { kind: "folder" }>;
  type FileEntry = Extract<FolderEntry, { kind: "track" }>;

  let {
    nav,
    player,
    favorites,
    toasts,
    playlistActions,
    folderId,
    folderLabel = "",
  }: {
    nav: Nav;
    player: Player;
    favorites: Favorites;
    toasts: Toasts;
    /// "Add to playlist" for a track: an OxiTide playlist takes it (V2-D21).
    playlistActions?: PlaylistActions;
    /// The folder shown; absent lists the library's roots.
    folderId?: string;
    folderLabel?: string;
  } = $props();

  // A folder is its own route, so this instance never changes folder (the
  // routed page re-mounts on each route).
  // svelte-ignore state_referenced_locally
  const id: string | null = folderId ?? null;

  /// One folder's entries as the library lists them: subfolders and tracks, in folder order.
  const entries = createPagedList<FolderEntry>((offset, limit) =>
    api.libraryFolder(LOCAL_SOURCE, id, { offset, limit }),
  );

  const subfolders = $derived(entries.items.filter((entry): entry is SubFolder => entry.kind === "folder"));

  /// A track entry as a row. The row keeps its object while the list grows, so the table's selection holds.
  const rowOf = memoizedBy((entry: FileEntry): TrackRow => {
    const { kind: _kind, ...row } = entry;
    return row;
  });
  const tracks = $derived(
    entries.items.flatMap((entry): TrackRow[] => (entry.kind === "track" ? [rowOf(entry)] : [])),
  );

  const origin = $derived<PlayFrom>(
    id === null
      ? { kind: "section", name: t("route.folders"), route: { name: "local-folders" } }
      : { kind: "section", name: folderLabel || t("route.folder"), route: { name: "local-folder", id, label: folderLabel } },
  );

  const view = createTrackView(
    () => tracks,
    async () => {
      await entries.ensureAll();
      if (entries.error !== "") throw new Error(libraryErrorMessage(entries.error));
    },
    { memoryKey: `local-folder:${id ?? "roots"}` },
  );

  function restart() {
    entries.reset();
    void entries.loadMore();
  }

  function loadMoreIfIdle() {
    if (!entries.loading && !entries.done) void entries.loadMore();
  }

  $effect(() => {
    untrack(restart);
  });

  // The tag editor saved files: the rows show their new titles.
  $effect(() => tagEditor.onSaved(() => untrack(restart)));

  /// Every track under `parent`, subfolders included, in the library's order.
  async function allTracks(parent: string | null): Promise<TrackRow[]> {
    const out: TrackRow[] = [];
    let offset = 0;
    for (;;) {
      const page = await api.libraryFolder(LOCAL_SOURCE, parent, { offset, limit: LIBRARY_PAGE });
      for (const entry of page.items) {
        if (entry.kind === "track") out.push(rowOf(entry));
        else out.push(...(await allTracks(entry.id)));
      }
      offset += page.items.length;
      if (page.items.length === 0 || offset >= page.total) return out;
    }
  }

  async function playFolder(shuffle: boolean) {
    try {
      const all = await allTracks(id);
      playLocalRows(origin, all, 0, toasts, shuffle);
    } catch (e) {
      toasts.show(libraryErrorMessage(errorMessage(e)), { severity: "error" });
    }
  }

  async function queueFolder() {
    try {
      const { rows } = playableFrom(await allTracks(id), 0);
      if (rows.length === 0) {
        toasts.show(t("local.playable.none"), { severity: "info" });
        return;
      }
      await api.queueAdd(rows.map(rowToQueueItem));
      toasts.show(t("table.oneQueued", { title: folderLabel }));
    } catch (e) {
      toasts.show(libraryErrorMessage(errorMessage(e)), { severity: "error" });
    }
  }

  async function playFrom(index: number) {
    const clicked = view.items[index];
    await entries.ensureAll();
    if (entries.error !== "") return;
    const start = visibleIndexOf(view.items, clicked, index);
    if (start < 0) return;
    playLocalRows(origin, view.items, start, toasts);
  }

  const title = $derived(id === null ? t("route.folders") : folderLabel || t("route.folder"));
</script>

<!-- A folder with tracks fills the view (the table scrolls, as on the Tracks page); one with
     only subfolders is a plain scrolling page, which keeps its clearance above the player bar. -->
<div class="folders-page" class:view-fill={tracks.length > 0}>
  <div class="list-head">
    <h2>{title}</h2>
    {#if id !== null}
      <!-- The Tracks pages' order: Shuffle, then Play; then this page's own Queue. -->
      <button class="list-action" onclick={() => playFolder(true)} aria-label={t("menu.shuffle")} title={t("menu.shuffle")}><Icon name="shuffle" size={16} /></button>
      <button class="list-action" onclick={() => playFolder(false)} aria-label={t("local.folders.playFolder")} title={t("local.folders.playFolder")}><Icon name="play" size={16} /></button>
      <button class="list-action" onclick={() => queueFolder()} aria-label={t("local.folders.queue")} title={t("local.folders.queue")}><Icon name="plus" size={16} /></button>
    {/if}
  </div>
  {#if entries.items.length === 0 && entries.loading}
    <Loading />
  {:else if entries.items.length === 0 && entries.error !== ""}
    <ErrorState message={libraryErrorMessage(entries.error)} onRetry={restart} />
  {:else if entries.items.length === 0 && entries.done}
    <EmptyState message={id === null ? t("local.empty") : t("local.folders.empty")} />
  {:else}
    {#if subfolders.length > 0}
      <ul class="folder-list">
        {#each subfolders as folder (folder.id)}
          <li>
            <button class="folder-row" onclick={() => nav.goto({ name: "local-folder", id: folder.id, label: folder.name })}>
              <Icon name="folder" size={18} />
              <span class="folder-name">{folder.name}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if tracks.length > 0}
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
    {/if}
    {#if entries.error !== ""}
      <ErrorState message={libraryErrorMessage(entries.error)} onRetry={loadMoreIfIdle} />
    {:else if !entries.done}
      <div class="sentinel" aria-hidden="true" use:endReached={{ key: entries.items.length, onEnd: loadMoreIfIdle }}></div>
    {/if}
  {/if}
</div>

<style>
  .list-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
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
  .folder-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 8px 0 12px;
    padding: 0;
    list-style: none;
  }
  /* Beside a track table, a long folder list scrolls on its own and leaves the table room. */
  .view-fill .folder-list {
    flex: none;
    max-height: 40%;
    overflow-y: auto;
  }
  /* A folder row: the folder mark and its name, one line each, like a menu row. */
  .folder-row {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    min-height: 40px;
    padding: 8px 12px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
  }
  .folder-row:hover,
  .folder-row:focus-visible {
    background: var(--surface-2);
    color: var(--text);
  }
  .folder-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (forced-colors: active) {
    .folder-row:focus-visible {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  .sentinel {
    height: 1px;
  }
</style>
