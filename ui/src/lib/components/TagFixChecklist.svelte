<script lang="ts">
  import type { TagHealthIssue } from "../api";
  import { t } from "../i18n.svelte";
  import type { TagFix } from "../tagFix.svelte";
  import { changesOf } from "../tagFixView";
  import { KIND_TEXT, issueKey, issueTitle } from "../tagHealthIssues";
  import TagChangeList from "./TagChangeList.svelte";
  import TagThumb from "./TagThumb.svelte";

  /// Several fixes with a tick each (*Review fixes*), or the albums that look like
  /// compilations. Unticked ones are left as they are.
  let { fix }: { fix: TagFix } = $props();

  const FIRST = 40;
  const MORE = 50;
  let limit = $state(FIRST);

  const albums = $derived(fix.mode === "compilations");
  const shown = $derived(fix.issues.slice(0, limit));
  const saving = $derived(fix.phase === "saving");

  const subtitle = (issue: TagHealthIssue) => (albums ? issue.artist : t(KIND_TEXT[issue.kind].name));
</script>

<ul class="list">
  {#each shown as issue (issueKey(issue))}
    {@const on = fix.isTicked(issue)}
    <li class:off={!on}>
      <label>
        <input type="checkbox" checked={on} disabled={saving} onchange={() => fix.toggle(issue)} />
        <TagThumb art={issue.art} size={34} />
        <span class="names">
          <span class="title">{issueTitle(issue)}</span>
          {#if subtitle(issue)}<span class="sub">{subtitle(issue)}</span>{/if}
        </span>
        <span class="count tnum">{t("tagHealth.fileCount", { count: issue.fix?.edits.length ?? 0 })}</span>
      </label>
      {#if !albums && fix.nowLoaded}
        <div class="body"><TagChangeList changes={changesOf(issue.fix?.edits ?? [], fix.now)} /></div>
      {/if}
    </li>
  {/each}
</ul>
{#if fix.issues.length > shown.length}
  <button type="button" class="link" onclick={() => (limit += MORE)}>
    {t("tagHealth.showMore", { count: Math.min(fix.issues.length - shown.length, MORE) })}
  </button>
{/if}

<style>
  .list {
    margin: 12px 0 0;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    list-style: none;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  label {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    cursor: pointer;
  }
  label:hover {
    background: var(--surface-2);
  }
  input {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }
  .names {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
  }
  .title,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-weight: 600;
  }
  .sub,
  .count {
    color: var(--text-muted);
    font-size: 12px;
  }
  .count {
    flex: none;
  }
  .body {
    padding: 0 12px 10px 38px;
  }
  /* Left out: its change stays readable, only quieter. */
  .off .names,
  .off .body,
  .off :global(.thumb) {
    opacity: 0.55;
  }
  .link {
    margin-top: 10px;
    color: var(--text-muted);
    font-size: 12px;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .link:hover {
    color: var(--text);
  }
</style>
