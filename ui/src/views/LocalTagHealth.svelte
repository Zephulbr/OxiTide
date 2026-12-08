<script lang="ts">
  import { untrack } from "svelte";
  import type { TagHealthIssue, TagHealthKind } from "../lib/api";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import TagFixDialog from "../lib/components/TagFixDialog.svelte";
  import { endReached } from "../lib/endReached";
  import { errorMessage } from "../lib/errors";
  import { createFileNames } from "../lib/fileNames.svelte";
  import { t } from "../lib/i18n.svelte";
  import { LOCAL_SOURCE, openLocalSetup } from "../lib/localLibrary";
  import type { Nav } from "../lib/nav.svelte";
  import type { TrackRef } from "../lib/refs";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { FILES_FIRST, FILES_MORE, createTagFix } from "../lib/tagFix.svelte";
  import { tagHealth } from "../lib/tagHealth.svelte";
  import { KIND_TEXT, canOpenEditor, editorTarget, fixLabel, groupByKind, issueKey } from "../lib/tagHealthIssues";
  import type { Toasts } from "../lib/toasts.svelte";

  /// The tag health page (V2-D40): the issues of the Local library's tags, grouped by kind,
  /// each row with its files and values, a one-click fix where the answer is clear (its
  /// button says the change), *Edit tags…* that opens the tag editor with the change filled
  /// in, and *Ignore*. `label` and the
  /// files' names are tag values: shown as text, never a key, an id or a log line.
  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  /// Rows rendered at first, and how many more each time the end of the list scrolls in. A
  /// messy library has thousands; only a window of them is ever in the DOM.
  const ROWS_FIRST = 100;
  const ROWS_MORE = 100;
  const IGNORED_FIRST = 25;

  const store = tagHealth;
  const view = $derived(store.view);
  const report = $derived(store.report);
  const local = $derived(sources.get(LOCAL_SOURCE));

  const fix = createTagFix();
  const fileNames = createFileNames();
  const names = $derived(fileNames.names);

  let limit = $state(ROWS_FIRST);
  /// Kinds folded shut, by kind.
  let folded = $state<Record<string, boolean>>({});
  /// Rows opened, by `issueKey`, with how many of their files are listed.
  let opened = $state<Record<string, number>>({});
  let ignoredOpen = $state(false);
  let ignoredLimit = $state(IGNORED_FIRST);
  /// Issues whose ignore or undo is in flight, by `issueKey`.
  let pending = $state<Record<string, boolean>>({});

  const groups = $derived(groupByKind(report?.issues ?? []));

  type Item = { type: "head"; kind: TagHealthKind; count: number } | { type: "issue"; issue: TagHealthIssue };

  /// One flat list of the group heads and the rows of the groups that are open, windowed by
  /// `limit`: the page grows as the reader scrolls, and a refresh keeps the rows' state.
  const items = $derived.by(() => {
    const list: Item[] = [];
    for (const group of groups) {
      list.push({ type: "head", kind: group.kind, count: group.issues.length });
      if (folded[group.kind]) continue;
      for (const issue of group.issues) list.push({ type: "issue", issue });
    }
    return list;
  });
  const visible = $derived(items.slice(0, limit));

  function loadMore() {
    if (limit < items.length) limit += ROWS_MORE;
  }

  function toggleKind(kind: TagHealthKind) {
    folded[kind] = !folded[kind];
  }

  function toggleRow(issue: TagHealthIssue) {
    const key = issueKey(issue);
    if (opened[key]) delete opened[key];
    else opened[key] = FILES_FIRST;
  }

  function moreFiles(issue: TagHealthIssue) {
    const key = issueKey(issue);
    opened[key] = Math.min(issue.files.length, (opened[key] ?? FILES_FIRST) + FILES_MORE);
  }

  // The names of the files of every open row, a page at a time. Keyed on the rows, not on a
  // click, so a refresh that brings new files to an open row names them too.
  $effect(() => {
    // Tracked, so names forgotten after a save are read again for the rows still open.
    void fileNames.names;
    const wanted: TrackRef[] = [];
    for (const item of visible) {
      if (item.type !== "issue") continue;
      const shownFiles = opened[issueKey(item.issue)] ?? 0;
      if (shownFiles > 0) wanted.push(...item.issue.files.slice(0, shownFiles));
    }
    if (wanted.length > 0) untrack(() => void fileNames.load(wanted));
  });

  function fileName(ref: string): string {
    const name = names[ref];
    return name ? name : t("tagHealth.file.unknown");
  }

  function openEditor(issue: TagHealthIssue) {
    const { refs, prefill } = editorTarget(issue);
    void tagEditor.open(refs, { prefill });
  }

  async function setIgnored(issue: TagHealthIssue, ignore: boolean) {
    const key = issueKey(issue);
    if (pending[key]) return;
    pending[key] = true;
    try {
      // The backend answers with its change event; the store reads the report again from it.
      if (ignore) await store.ignore(issue);
      else await store.unignore(issue);
    } catch (failure) {
      toasts.show(errorMessage(failure), { severity: "error" });
    } finally {
      delete pending[key];
    }
  }

  // A fresh read on arrival (the boot read may be old); never inside a tracked scope.
  $effect(() => {
    untrack(() => void store.refresh());
  });

  // Files were saved (by the editor or a fix): the names read before are stale.
  $effect(() => tagEditor.onSaved(() => fileNames.clear()));
</script>

<div class="health">
  <header class="page-head">
    <div class="title-block">
      <h2>{t("route.tagHealth")}</h2>
      {#if view === "ready" && report}
        <span class="summary tnum">{t("tagHealth.summary", { count: report.count, tracks: report.tracks })}</span>
      {/if}
    </div>
  </header>

  {#if view === "loading"}
    <Loading />
  {:else if view === "error"}
    <ErrorState message={store.error} onRetry={() => void store.refresh()} />
  {:else if view === "off"}
    <EmptyState
      message={t("tagHealth.empty.off")}
      action={local?.state === "needs_setup" ? { label: t("nav.local.setUp"), run: () => openLocalSetup(nav) } : undefined}
    />
  {:else if view === "notChecked"}
    <EmptyState message={t("tagHealth.empty.notChecked")} />
  {:else if report}
    {#if store.error !== ""}
      <ErrorState message={store.error} onRetry={() => void store.refresh()} />
    {/if}

    {#if report.count === 0}
      <div class="clean">
        <h2 class="clean-title">{t("tagHealth.empty.clean")}</h2>
        <p class="muted">{t("tagHealth.empty.cleanDetail", { tracks: report.tracks })}</p>
      </div>
    {:else}
      <div class="list">
        {#each visible as item, index (item.type === "head" ? `head:${item.kind}` : issueKey(item.issue))}
          {#if item.type === "head"}
            {@const text = KIND_TEXT[item.kind]}
            <div class="kind" class:first={index === 0}>
              <h3>
                <button
                  type="button"
                  class="kind-toggle"
                  aria-expanded={!folded[item.kind]}
                  onclick={() => toggleKind(item.kind)}
                >
                  <Icon name={folded[item.kind] ? "chevron-right" : "chevron-down"} size={16} />
                  <span class="kind-name">{t(text.name)}</span>
                  <span class="kind-count tnum">{item.count}</span>
                </button>
              </h3>
              {#if !folded[item.kind]}<p class="kind-help muted">{t(text.help)}</p>{/if}
            </div>
          {:else}
            {@const issue = item.issue}
            {@const key = issueKey(issue)}
            {@const shownFiles = opened[key] ?? 0}
            {@const fixText = fixLabel(issue)}
            <div class="row" class:open={shownFiles > 0}>
              <button
                type="button"
                class="row-main"
                aria-expanded={shownFiles > 0}
                aria-describedby={`tag-issue-${index}`}
                onclick={() => toggleRow(issue)}
              >
                <Icon name={shownFiles > 0 ? "chevron-down" : "chevron-right"} size={16} />
                <span class="label" id={`tag-issue-${index}`}>{issue.label}</span>
                <span class="files-count tnum muted">{t("tagHealth.fileCount", { count: issue.files.length })}</span>
              </button>
              <!-- The one-click fix says what it changes and leads; the editor follows; Ignore is
                   quiet. A long value is cut with an ellipsis, the whole of it in the tooltip
                   and the accessible name. -->
              <div class="actions">
                {#if fixText !== null}
                  <Button
                    variant="primary"
                    icon="wrench"
                    class="fix-now"
                    title={fixText}
                    aria-describedby={`tag-issue-${index}`}
                    onclick={() => fix.open(issue)}
                  >
                    <span class="fix-text">{fixText}</span>
                  </Button>
                {/if}
                {#if canOpenEditor(issue)}
                  <Button icon="pencil" aria-describedby={`tag-issue-${index}`} onclick={() => openEditor(issue)}>
                    {t("tagHealth.action.editTags")}
                  </Button>
                {/if}
                <button
                  type="button"
                  class="quiet"
                  aria-describedby={`tag-issue-${index}`}
                  disabled={pending[key]}
                  onclick={() => void setIgnored(issue, true)}
                >
                  <Icon name="eye-off" size={14} />
                  {t("tagHealth.action.ignore")}
                </button>
              </div>
              {#if shownFiles > 0}
                <div class="detail">
                  {#if issue.values.length > 0}
                    <p class="detail-head">{t("tagHealth.values.heading")}</p>
                    <ul class="values">
                      {#each issue.values as entry, valueIndex (valueIndex)}
                        <li>
                          <span class="value" class:unset={entry.value === null}>
                            {entry.value ?? t("tagHealth.value.notSet")}
                          </span>
                          <span class="muted tnum">{t("tagHealth.fileCount", { count: entry.count })}</span>
                        </li>
                      {/each}
                    </ul>
                  {/if}
                  <p class="detail-head">{t("tagEditor.files", { count: issue.files.length })}</p>
                  <ul class="file-list">
                    {#each issue.files.slice(0, shownFiles) as ref (ref)}
                      <li>{fileName(ref)}</li>
                    {/each}
                  </ul>
                  {#if issue.files.length > shownFiles}
                    <button type="button" class="more" onclick={() => moreFiles(issue)}>
                      {t("tagHealth.showMore", { count: Math.min(issue.files.length - shownFiles, FILES_MORE) })}
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
        {/each}
        {#if visible.length < items.length}
          <div class="sentinel" aria-hidden="true" use:endReached={{ key: visible.length, onEnd: loadMore }}></div>
        {/if}
      </div>
    {/if}

    {#if report.ignored.length > 0}
      <section class="ignored">
        <h3>
          <button type="button" class="kind-toggle" aria-expanded={ignoredOpen} onclick={() => (ignoredOpen = !ignoredOpen)}>
            <Icon name={ignoredOpen ? "chevron-down" : "chevron-right"} size={16} />
            <span class="kind-name">{t("tagHealth.ignored.heading", { count: report.ignored.length })}</span>
          </button>
        </h3>
        {#if ignoredOpen}
          <p class="kind-help muted">{t("tagHealth.ignored.help")}</p>
          {#each report.ignored.slice(0, ignoredLimit) as issue, index (issueKey(issue))}
            <div class="row ignored-row">
              <span class="row-main static">
                <span class="label" id={`tag-ignored-${index}`}>{issue.label}</span>
                <span class="files-count muted">{t(KIND_TEXT[issue.kind].name)}</span>
              </span>
              <div class="actions">
                <Button
                  icon="undo-2"
                  aria-describedby={`tag-ignored-${index}`}
                  disabled={pending[issueKey(issue)]}
                  onclick={() => void setIgnored(issue, false)}
                >
                  {t("common.undo")}
                </Button>
              </div>
            </div>
          {/each}
          {#if report.ignored.length > ignoredLimit}
            <button type="button" class="more" onclick={() => (ignoredLimit += ROWS_MORE)}>
              {t("tagHealth.showMore", { count: Math.min(report.ignored.length - ignoredLimit, ROWS_MORE) })}
            </button>
          {/if}
        {/if}
      </section>
    {/if}
  {/if}
</div>

<TagFixDialog {fix} />

<style>
  .health {
    container-type: inline-size;
    padding-inline: 24px;
  }
  .title-block {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .title-block h2 {
    margin: 0;
  }
  .summary {
    color: color-mix(in srgb, var(--text) 62%, transparent);
    font-size: 14px;
  }
  .clean {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-block: 12px;
  }
  .clean-title {
    margin: 0;
  }
  .clean p {
    margin: 0;
  }
  /* Capped, so on a wide window each row's actions sit by its album instead of across the
     page from it. */
  .list,
  .ignored {
    max-width: 960px;
  }
  .list {
    display: flex;
    flex-direction: column;
  }
  .kind {
    margin-top: 22px;
  }
  .kind.first {
    margin-top: 4px;
  }
  .kind h3,
  .ignored h3 {
    margin: 0;
    font-size: 15px;
  }
  .kind-toggle {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 4px 0;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    text-align: left;
  }
  .kind-count {
    min-width: 22px;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
    text-align: center;
  }
  .kind-help {
    margin: 0 0 6px 24px;
    font-size: 13px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 2px 12px;
    padding: 4px 8px;
    border-radius: var(--radius-control);
  }
  .row:hover,
  .row.open {
    background: var(--surface-2);
  }
  .row-main {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 6px 0;
    color: var(--text);
    font: inherit;
    text-align: left;
  }
  .row-main.static {
    gap: 12px;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .files-count {
    flex: none;
    font-size: 12px;
  }
  /* The shared compact `Button` (the `.tool-btn` recipe): the same object as every other
     button in the app. */
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    min-width: 0;
  }
  /* The fix says its value; a long one (an album artist, a genre list) is cut, never the
     row's label. The whole text is the button's tooltip and accessible name. */
  .actions :global(.fix-now) {
    max-width: min(340px, 100%);
    min-width: 0;
  }
  .fix-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Ignore: a quiet text button, so the fix and the editor read first. */
  .quiet {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font: inherit;
    font-size: 13px;
  }
  .quiet:hover:not(:disabled) {
    color: var(--text);
  }
  .quiet:disabled {
    opacity: 0.6;
    cursor: default;
  }
  /* Narrow column: the actions drop under the label (a container query, not a JS width). */
  @container (max-width: 560px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
    }
    .actions {
      justify-content: flex-start;
      padding-left: 24px;
    }
  }
  .detail {
    grid-column: 1 / -1;
    padding: 2px 0 8px 24px;
  }
  .detail-head {
    margin: 8px 0 4px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .values,
  .file-list {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 13px;
  }
  .values li {
    display: flex;
    gap: 10px;
    align-items: baseline;
    padding: 2px 0;
  }
  .value {
    overflow-wrap: anywhere;
  }
  .value.unset {
    color: var(--text-muted);
  }
  .file-list li {
    padding: 2px 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .more {
    margin-top: 4px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .more:hover {
    color: var(--text);
  }
  .ignored {
    margin-top: 28px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .sentinel {
    height: 1px;
  }
</style>
