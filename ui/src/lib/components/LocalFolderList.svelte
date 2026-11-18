<script lang="ts">
  import type { LocalBadge, LocalRootDto } from "../api";
  import { t } from "../i18n.svelte";
  import Icon from "./Icon.svelte";
  /// The Local library's folders: the volume label (or path) and whether the folder is on
  /// a USB drive or this PC. An unknown drive shows no badge.
  let { roots }: { roots: LocalRootDto[] } = $props();

  function badgeText(badge: LocalBadge): string | null {
    if (badge === "usb") return t("onboarding.badgeUsb");
    if (badge === "this_pc") return t("onboarding.badgeThisPc");
    return null;
  }
</script>

<ul class="folders" aria-label={t("onboarding.foldersLabel")}>
  {#each roots as root (root.id)}
    {@const badge = badgeText(root.badge)}
    <li class="folder">
      <Icon name="folder" size={16} />
      <span class="where">
        <span class="name">{root.volume_label ?? root.path ?? t("onboarding.folderUnnamed")}</span>
        {#if root.path !== null && root.volume_label !== null}<span class="path">{root.path}</span>{/if}
      </span>
      {#if badge !== null}<span class="badge">{badge}</span>{/if}
    </li>
  {:else}
    <li class="empty">{t("onboarding.noFolders")}</li>
  {/each}
</ul>

<style>
  .folders {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .folder {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
  }
  .folder :global(svg) {
    flex: none;
    color: var(--text-muted);
  }
  .where {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .name,
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .path {
    color: var(--text-muted);
    font-size: 12px;
  }
  .badge {
    flex: none;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .empty {
    padding: 10px 2px;
    color: var(--text-muted);
  }
</style>
