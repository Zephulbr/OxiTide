<script lang="ts">
  import type { CollectionEntry, Playlist } from "../api";
  import type { CollectionActions } from "../collectionActions.svelte";
  import type { CollectionTree } from "../collection.svelte";
  import { dragDrop, type DropZone } from "../dragDrop.svelte";
  import type { DragPayload } from "../dragPayload";
  import { playlistDropKey, playlistDropZone } from "../playlistDrop";
  import type { PlaylistActions } from "../playlists.svelte";
  import { folderMeta } from "../folderMeta.svelte";
  import { collectionFolderMenuItems, collectionPlaylistMenuItems } from "../menus";
  import { later } from "../later.svelte";
  import { collaboratorsDialog } from "../collaborators.svelte";
  import type { Nav } from "../nav.svelte";
  import { playlistRecency } from "../playlistRecency.svelte";
  import { shownEntries } from "../playlistSort";
  import { playlistView } from "../playlistView.svelte";
  import { playSource, playlistRowState } from "../playSource.svelte";
  import Icon from "./Icon.svelte";
  import Loading from "./Loading.svelte";
  import PlaylistCover from "./PlaylistCover.svelte";
  import PlaylistTree from "./PlaylistTree.svelte";
  import TreeRow from "./TreeRow.svelte";
  import { t } from "../i18n.svelte";

  let {
    entries,
    collection,
    nav,
    actions,
    rail = false,
    playing = false,
    parentId = "root",
    playlistActions,
  }: {
    entries: readonly CollectionEntry[];
    collection: CollectionTree;
    nav: Nav;
    actions: CollectionActions;
    /// Makes playlist rows drop targets for dragged tracks (drag-to-playlist
    /// spec §4.2); without it the tree takes no drops.
    playlistActions?: PlaylistActions;
    rail?: boolean;
    /// Playback is running: the playing source's mark spins.
    playing?: boolean;
    /// The folder these entries sit in ("root" at the top), for Move.
    parentId?: string;
  } = $props();

  const recency = playlistRecency();
  const view = playlistView();
  const colors = folderMeta();

  // Folders first, then the selected sort/filter; reactive so pressing Play or
  // changing the header menu reorders the tree immediately.
  const rows = $derived(shownEntries(entries, view.prefs, (uuid) => recency.rank(uuid)));

  function openFolder(id: string, label: string) {
    nav.goto({ name: "folder", id, label });
  }

  function openPlaylist(id: string) {
    nav.goto({ name: "playlist", id });
  }

  /// A playlist row as a drop target; a zone with no verdict when the tree
  /// takes no drops.
  function playlistZone(entry: Playlist): DropZone {
    if (!playlistActions) return { key: playlistDropKey(entry.uuid) };
    return playlistDropZone(entry, playlistActions, () => openPlaylist(entry.uuid));
  }

  /// A collapsed folder springs open under a drag that rests on it (DD-D9).
  const SPRING_MS = 600;
  function folderZone(id: string): DropZone {
    if (rail || !playlistActions) return { key: `folder:${id}` };
    return {
      key: `folder:${id}`,
      spring: {
        ms: SPRING_MS,
        open: () => {
          if (!collection.isExpanded(id)) void collection.toggleFolder(id);
        },
      },
    };
  }

  /// A playlist row drags the playlist itself (onto another playlist or the
  /// queue), like its card on the Playlists page.
  function playlistPayload(entry: Playlist): DragPayload {
    return {
      kind: "collection",
      target: { kind: "playlist", id: entry.uuid, title: entry.title },
      cover: entry.squareImage ?? entry.image ?? null,
    };
  }

  function dropState(uuid: string): "target" | "refused" | null {
    if (dragDrop.targetKey !== playlistDropKey(uuid)) return null;
    return dragDrop.verdict?.ok ? "target" : "refused";
  }
</script>

{#each rows as entry (entry.kind === "folder" ? `f:${entry.id}` : `p:${entry.uuid}`)}
  {#if entry.kind === "folder"}
    {@const open = nav.route.name === "folder" && nav.route.id === entry.id}
    <TreeRow
      title={entry.name}
      {rail}
      active={open}
      current={open}
      onclick={() => (rail ? nav.goto({ name: "playlists" }) : void collection.toggleFolder(entry.id))}
      zone={folderZone(entry.id)}
      menu={() =>
        collectionFolderMenuItems({
          folder: entry,
          open: () => openFolder(entry.id, entry.name),
          rename: () => actions.openRenameFolder(entry),
          remove: () => actions.openRemove(entry),
        })}
    >
      {#snippet thumb()}
        <span class="folder" class:tinted={colors.hue(entry.id) !== null} style:--hue={colors.hue(entry.id) ?? undefined}
          ><Icon name="folder" size={rail ? 20 : 18} /></span
        >
      {/snippet}
      {#snippet trailing()}
        <Icon name={collection.isExpanded(entry.id) ? "chevron-down" : "chevron-right"} size={16} />
      {/snippet}
    </TreeRow>
    {#if !rail && collection.isExpanded(entry.id)}
      {#if collection.isLoading(entry.id)}
        <div class="tree-note"><Loading /></div>
      {:else if collection.children(entry.id)?.length === 0}
        <p class="muted tree-note">{t("tree.empty")}</p>
      {:else if collection.children(entry.id) !== null}
        <div class="nested">
          <PlaylistTree
            entries={collection.children(entry.id) ?? []}
            {collection}
            {nav}
            {actions}
            {rail}
            {playing}
            {playlistActions}
            parentId={entry.id}
          />
        </div>
      {/if}
    {/if}
  {:else}
    {@const isActive = nav.route.name === "playlist" && nav.route.id === entry.uuid}
    {@const rowState = playlistRowState(playSource.playlistId === entry.uuid, isActive)}
    {@const drop = dropState(entry.uuid)}
    {@const adding = dragDrop.pending.has(playlistDropKey(entry.uuid))}
    {@const marked = rowState === "source" || rowState === "source-active"}
    <!-- The row the queue was started from says so in its name (its record is hidden from
         screen readers); the source's name then no longer does (SB-D6). -->
    <TreeRow
      title={entry.title}
      count={entry.numberOfTracks}
      label={marked
        ? t("nav.playlistWithStatus", { playlist: entry.title, status: t(playing ? "nav.source.playing" : "nav.source.paused") })
        : undefined}
      {rail}
      active={rowState === "active" || rowState === "source-active"}
      source={marked}
      current={isActive}
      {drop}
      {adding}
      {marked}
      {playing}
      onclick={() => openPlaylist(entry.uuid)}
      zone={playlistZone(entry)}
      drag={() => playlistPayload(entry)}
      menu={() =>
        collectionPlaylistMenuItems({
          playlist: entry,
          open: () => openPlaylist(entry.uuid),
          rename: () => actions.openRenamePlaylist(entry),
          remove: () => actions.openRemove(entry),
          move: () => actions.openMove(entry, parentId),
          later: { active: later.has("playlist", entry.uuid), toggle: () => void later.toggle("playlist", entry.uuid) },
          collaborators: () => collaboratorsDialog.open({ uuid: entry.uuid, title: entry.title }),
        })}
    >
      {#snippet thumb()}
        <PlaylistCover owned={entry.owned} playlist={entry.uuid} image={entry.squareImage} size={80} radius={6} alt="" />
      {/snippet}
    </TreeRow>
  {/if}
{/each}

<style>
  /* The rows themselves are TreeRow's. A folder's icon sits centred in the cover square;
     a user-picked folder colour (lib/folderMeta) tints the icon only. */
  .folder {
    display: grid;
    place-items: center;
  }
  .folder.tinted {
    color: oklch(var(--folder-l) var(--folder-c) var(--hue));
  }
  .nested {
    margin-left: 14px;
  }
  /* Under the labels: row padding + cover + gap. */
  .tree-note {
    padding-left: calc(9px + var(--thumb-size) + 14px + 11px);
  }
</style>
