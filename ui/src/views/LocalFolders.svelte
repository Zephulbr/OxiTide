<script lang="ts">
  import { untrack } from "svelte";
  import { api, type FolderEntry, type LocalRootDto } from "../lib/api";
  import Cover from "../lib/components/Cover.svelte";
  import { formatTotalDuration } from "../lib/format";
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
  import type { FolderCrumb, Nav } from "../lib/nav.svelte";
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
    trail = [],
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
    /// The folders above it, outermost first (the path line).
    trail?: readonly FolderCrumb[];
  } = $props();

  /// The library folders' drives, in the same order as the roots listed here (both
  /// follow `[local] roots`): the root cards' badge, path and connected state.
  let drives = $state<LocalRootDto[]>([]);
  $effect(() => {
    if (folderId !== undefined) return;
    untrack(() => {
      api
        .localRoots()
        .then((list) => (drives = list))
        .catch(() => {});
    });
  });

  function badgeLabel(drive: LocalRootDto | undefined): string {
    if (drive?.badge === "usb") return t("onboarding.badgeUsb");
    if (drive?.badge === "this_pc") return t("onboarding.badgeThisPc");
    return "";
  }

  function summary(folder: SubFolder): string {
    if (folder.tracks === undefined) return "";
    if (folder.tracks === 0) return t("local.folders.noTracks");
    return t("local.folders.summary", {
      count: folder.tracks,
      time: formatTotalDuration(folder.duration_secs ?? 0),
    });
  }

  /// A subfolder's route: its trail is this folder's plus this folder.
  function open(folder: SubFolder) {
    const here = id === null ? [] : [...trail, { id, label: folderLabel || t("route.folder") }];
    nav.goto({ name: "local-folder", id: folder.id, label: folder.name, trail: here.length > 0 ? here : undefined });
  }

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
  {#if id !== null}
    <!-- The path line: Folders, then each folder above this one. -->
    <nav class="trail" aria-label={t("local.folders.trail")}>
      <button type="button" class="crumb" onclick={() => nav.goto({ name: "local-folders" })}>{t("route.folders")}</button>
      {#each trail as crumb, i (crumb.id)}
        <Icon name="chevron-right" size={12} />
        <button
          type="button"
          class="crumb"
          onclick={() =>
            nav.goto({ name: "local-folder", id: crumb.id, label: crumb.label, trail: i > 0 ? trail.slice(0, i) : undefined })}
        >{crumb.label}</button>
      {/each}
    </nav>
  {/if}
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
    {#if id === null}
      <!-- The library folders as cards: what each holds, its drive, and whether it is
           connected. -->
      <ul class="drives">
        {#each subfolders as folder, i (folder.id)}
          {@const drive = drives[i]}
          <li>
            <button class="drive" class:away={drive !== undefined && !drive.available} onclick={() => open(folder)}>
              <span class="drive-art" class:collage={folder.covers?.length === 4}>
                {#if folder.covers?.length === 4}
                  {#each folder.covers as cover, n (n)}<Cover uuid={cover} size={80} radius={0} alt="" />{/each}
                {:else if folder.art}
                  <Cover uuid={folder.art} size={160} radius={8} alt="" />
                {:else}
                  <Icon name="hard-drive" size={28} />
                {/if}
              </span>
              <span class="drive-text">
                <span class="drive-name">{folder.name}</span>
                <span class="drive-meta">{summary(folder)}</span>
                {#if drive?.path}<span class="drive-path" title={drive.path}>{drive.path}</span>{/if}
                <span class="drive-tags">
                  {#if badgeLabel(drive)}<span class="tag">{badgeLabel(drive)}</span>{/if}
                  {#if drive !== undefined && !drive.available}<span class="tag away-tag">{t("local.folders.away")}</span>{/if}
                </span>
              </span>
            </button>
          </li>
        {/each}
      </ul>
    {:else if subfolders.length > 0}
      <!-- Subfolders: a cover from inside each, what it holds, and its album when the
           whole folder is one. -->
      <ul class="folder-list">
        {#each subfolders as folder (folder.id)}
          <li class="folder-item">
            <button class="folder-row" onclick={() => open(folder)}>
              <span class="folder-art">
                {#if folder.art}
                  <Cover uuid={folder.art} size={80} radius={4} alt="" />
                {:else}
                  <Icon name="folder" size={18} />
                {/if}
              </span>
              <span class="folder-text">
                <span class="folder-name">{folder.name}</span>
                {#if summary(folder)}<span class="folder-meta">{summary(folder)}</span>{/if}
              </span>
            </button>
            {#if folder.album}
              {@const album = folder.album}
              <button
                type="button"
                class="album-link"
                title={t("local.folders.openAlbum")}
                onclick={() => nav.goto({ name: "album", id: album })}
              ><Icon name="disc-3" size={14} />{t("local.folders.album")}</button>
            {/if}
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
  /* The same side padding as the other Local pages (Albums, Artists). */
  .folders-page {
    padding-inline: 24px;
  }
  .trail {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    margin-bottom: 6px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .crumb {
    max-width: 24ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }
  .crumb:hover,
  .crumb:focus-visible {
    color: var(--text);
    text-decoration: underline;
  }
  /* The library folders: cards in a grid that wraps by width (CSS only). */
  .drives {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(340px, 100%), 1fr));
    gap: 14px;
    margin: 18px 0 0;
    padding: 0;
    list-style: none;
  }
  .drive {
    display: flex;
    align-items: center;
    gap: 16px;
    width: 100%;
    padding: 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
    text-align: left;
    transition: background var(--dur-state) var(--ease-enter);
  }
  .drive:hover,
  .drive:focus-visible {
    background: var(--surface-2);
  }
  .drive.away {
    opacity: 0.7;
  }
  .drive-art {
    display: grid;
    flex: none;
    place-items: center;
    width: 88px;
    height: 88px;
    overflow: hidden;
    border-radius: 8px;
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .drive-art :global(img) {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  /* A drive with four or more covers shows its four most used, two by two, edge
     to edge in the same rounded square (the artists' collage, T6). */
  .drive-art.collage {
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
    place-items: stretch;
  }
  .drive-art.collage :global(.cover) {
    width: 100%;
    height: 100%;
  }
  .drive-text {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .drive-name {
    overflow: hidden;
    color: var(--text);
    font-size: 16px;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drive-meta {
    color: var(--text-muted);
    font-size: 13px;
  }
  .drive-path {
    overflow: hidden;
    color: var(--text-muted);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drive-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 4px;
  }
  .tag {
    padding: 1px 8px;
    border: 1px solid var(--line);
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 11px;
  }
  .away-tag {
    border-color: color-mix(in srgb, var(--warning) 50%, transparent);
    color: var(--warning);
  }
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
  /* A folder row: a cover from inside it (or the folder mark), its name and what it
     holds, and an Album link when the whole folder is one album. */
  .folder-item {
    display: flex;
    align-items: center;
    gap: 8px;
    border-radius: var(--radius-control);
  }
  .folder-item:hover,
  .folder-item:focus-within {
    background: var(--surface-2);
  }
  .folder-row {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: 12px;
    min-width: 0;
    min-height: 52px;
    padding: 6px 12px;
    color: var(--text-muted);
    text-align: left;
  }
  .folder-row:hover,
  .folder-row:focus-visible {
    color: var(--text);
  }
  .folder-art {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    overflow: hidden;
    border-radius: 4px;
    background: var(--surface-2);
  }
  .folder-art :global(img) {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .folder-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .folder-name {
    min-width: 0;
    overflow: hidden;
    color: var(--text);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .folder-meta {
    font-size: 12.5px;
  }
  .album-link {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    margin-right: 10px;
    padding: 4px 10px;
    border: 1px solid var(--line);
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .album-link:hover,
  .album-link:focus-visible {
    color: var(--text);
    background: var(--surface-3);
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
