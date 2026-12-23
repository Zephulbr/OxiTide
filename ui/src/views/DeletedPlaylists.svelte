<script lang="ts">
  import { untrack } from "svelte";
  import { api, type DeletedPlaylist } from "../lib/api";
  import { dayText } from "../lib/backups";
  import ConfirmDialog from "../lib/components/ConfirmDialog.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import OxitidePlaylistCover from "../lib/components/OxitidePlaylistCover.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import { deletedPlaylists } from "../lib/deletedPlaylists.svelte";
  import { errorMessage } from "../lib/errors";
  import { t } from "../lib/i18n.svelte";
  import { menu } from "../lib/menu.svelte";
  import type { Toasts } from "../lib/toasts.svelte";

  /// Recently deleted (BK-D18): the OxiTide playlists deleted in the last 30 days, each with
  /// *Bring back* and, in its menu, *Delete now*. TIDAL's playlists are never here.
  let { toasts }: { toasts: Toasts } = $props();

  let deleting = $state.raw<DeletedPlaylist | null>(null);
  /// The playlists a change is running on.
  let busy = $state.raw<ReadonlySet<string>>(new Set());

  $effect(() => {
    untrack(() => {
      deletedPlaylists.start();
      // One whose time is up leaves the list by itself: ask again.
      void deletedPlaylists.refresh();
    });
  });

  async function change(playlist: DeletedPlaylist, work: () => Promise<unknown>, done: string) {
    if (busy.has(playlist.id)) return;
    busy = new Set([...busy, playlist.id]);
    try {
      await work();
      toasts.show(done, { severity: "success" });
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    } finally {
      busy = new Set([...busy].filter((id) => id !== playlist.id));
      await deletedPlaylists.refresh();
    }
  }

  const bringBack = (playlist: DeletedPlaylist) =>
    void change(playlist, () => api.oxitidePlaylistUndelete(playlist.id), t("backups.undo.done", { name: playlist.name }));

  function deleteNow(playlist: DeletedPlaylist) {
    deleting = null;
    void change(playlist, () => api.oxitidePlaylistDeleteForGood(playlist.id), t("deleted.gone", { name: playlist.name }));
  }

  function openMenu(event: MouseEvent, playlist: DeletedPlaylist) {
    const button = event.currentTarget as HTMLElement;
    const rect = button.getBoundingClientRect();
    const item = {
      id: "delete",
      label: t("deleted.now"),
      icon: "trash-2" as const,
      danger: true,
      run: () => (deleting = playlist),
    };
    menu.show(rect.right, rect.bottom + 4, [item], button, { align: "end" });
  }
</script>

<header class="page-head">
  <div class="title-block">
    <h2>{t("route.deletedPlaylists")}</h2>
    <p>{t("deleted.intro")}</p>
  </div>
</header>

{#if !deletedPlaylists.loaded}
  <Loading />
{:else if deletedPlaylists.error !== "" && deletedPlaylists.list.length === 0}
  <ErrorState message={deletedPlaylists.error} onRetry={() => void deletedPlaylists.refresh()} />
{:else if deletedPlaylists.list.length === 0}
  <EmptyState message={t("deleted.empty")} />
{:else}
  <ul>
    {#each deletedPlaylists.list as playlist (playlist.id)}
      <li aria-busy={busy.has(playlist.id)}>
        <span class="cover"><OxitidePlaylistCover arts={playlist.covers} size={160} radius={6} /></span>
        <div class="text">
          <span class="name">{playlist.name}</span>
          <span class="facts tnum">
            {t("deleted.row", {
              count: playlist.count,
              day: dayText(playlist.deleted_at),
              until: dayText(playlist.until),
            })}
          </span>
        </div>
        <Button icon="rotate-ccw" disabled={busy.has(playlist.id)} onclick={() => bringBack(playlist)}>
          {t("backups.undo.do")}
        </Button>
        <button
          class="more"
          aria-haspopup="menu"
          aria-label={t("deleted.more", { name: playlist.name })}
          disabled={busy.has(playlist.id)}
          onclick={(event) => openMenu(event, playlist)}
        >
          <Icon name="ellipsis" size={16} />
        </button>
      </li>
    {/each}
  </ul>
{/if}

{#if deleting !== null}
  {@const playlist = deleting}
  <ConfirmDialog
    title={t("deleted.confirmTitle", { name: playlist.name })}
    message={t("deleted.confirm")}
    confirmLabel={t("deleted.now")}
    onconfirm={() => deleteNow(playlist)}
    oncancel={() => (deleting = null)}
  />
{/if}

<style>
  .title-block h2 {
    margin: 0;
  }
  .title-block p {
    margin: 6px 0 0;
    color: var(--text-muted);
  }
  ul {
    max-width: 860px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 10px 0;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .cover {
    flex: none;
    width: 44px;
    height: 44px;
  }
  .text {
    display: flex;
    flex: 1 1 200px;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .facts {
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .more {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .more:hover:not(:disabled) {
    background: var(--surface-3);
    color: var(--text);
  }
</style>
