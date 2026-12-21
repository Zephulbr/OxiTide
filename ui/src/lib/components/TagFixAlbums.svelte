<script lang="ts">
  import type { TagEdit } from "../api";
  import { t } from "../i18n.svelte";
  import type { TagFix } from "../tagFix.svelte";
  import { albumGroups, changesOf, fileName } from "../tagFixView";
  import TagChangeList from "./TagChangeList.svelte";
  import TagThumb from "./TagThumb.svelte";

  /// One fix as its dialog shows it: a block per album with what its files say now and what
  /// they will say. Files that each get a value of their own are listed one by one; otherwise
  /// their names are behind *Show the files*.
  let { fix }: { fix: TagFix } = $props();

  const ALBUMS_FIRST = 20;
  const FILES_FIRST = 20;
  const MORE = 50;

  let albumLimit = $state(ALBUMS_FIRST);
  let namesShown = $state(false);
  /// How many files of an album are listed, by its key.
  let fileLimits = $state<Record<string, number>>({});

  const groups = $derived(fix.nowLoaded ? albumGroups(fix.edits, fix.now) : []);
  const shown = $derived(groups.slice(0, albumLimit));
  const foldable = $derived(groups.some((group) => !group.perFile));

  const limitOf = (key: string) => fileLimits[key] ?? FILES_FIRST;

  const ownChange = (edit: TagEdit) => changesOf([edit], fix.now);
</script>

{#each shown as group (group.key)}
  {@const limit = limitOf(group.key)}
  <section class="album">
    <header>
      <TagThumb art={group.art ? [group.art] : []} size={34} />
      <span class="names">
        <span class="title">{group.title ?? t("tagHealth.file.noAlbum")}</span>
        <span class="by">
          {#if group.artist}<span>{group.artist}</span>{/if}
          {#if group.year !== null}<span class="tnum">{group.year}</span>{/if}
        </span>
      </span>
      <span class="count tnum">{t("tagHealth.fileCount", { count: group.edits.length })}</span>
    </header>
    <div class="body">
      {#if !group.perFile}<TagChangeList changes={group.changes} />{/if}
      {#if group.perFile || namesShown}
        <ul class="files" class:below={!group.perFile}>
          {#each group.edits.slice(0, limit) as edit (edit.ref)}
            <li>
              <span class="file">{fileName(edit.ref, fix.now)}</span>
              {#if group.perFile}<TagChangeList changes={ownChange(edit)} />{/if}
            </li>
          {/each}
        </ul>
        {#if group.edits.length > limit}
          <button type="button" class="link" onclick={() => (fileLimits[group.key] = limit + MORE)}>
            {t("tagHealth.showMore", { count: Math.min(group.edits.length - limit, MORE) })}
          </button>
        {/if}
      {/if}
    </div>
  </section>
{/each}
{#if groups.length > shown.length}
  <button type="button" class="link" onclick={() => (albumLimit += MORE)}>
    {t("tagHealth.showMore", { count: Math.min(groups.length - shown.length, MORE) })}
  </button>
{/if}
{#if foldable}
  <button type="button" class="link" aria-expanded={namesShown} onclick={() => (namesShown = !namesShown)}>
    {namesShown ? t("tagHealth.fix.hideFiles") : t("tagHealth.fix.showFiles", { count: fix.edits.length })}
  </button>
{/if}

<style>
  .album {
    margin-top: 12px;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    background: var(--surface-2);
  }
  .names {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
  }
  .title {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .by {
    display: flex;
    gap: 8px;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .by span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    flex: none;
    color: var(--text-muted);
    font-size: 12px;
  }
  .body {
    padding: 10px 12px;
  }
  .files {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 13px;
  }
  .files.below {
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .files li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 2px 14px;
    padding: 3px 0;
  }
  .file {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .link {
    margin-top: 10px;
    color: var(--text-muted);
    font-size: 12px;
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, var(--text) 25%, transparent);
    text-underline-offset: 2px;
  }
  .link:hover {
    color: var(--text);
  }
</style>
