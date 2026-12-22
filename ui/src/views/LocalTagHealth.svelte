<script lang="ts">
  import { untrack } from "svelte";
  import { api, type TagHealthIssue } from "../lib/api";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import TagFixDialog from "../lib/components/TagFixDialog.svelte";
  import TagHealthRow from "../lib/components/TagHealthRow.svelte";
  import { endReached } from "../lib/endReached";
  import { errorMessage } from "../lib/errors";
  import { createFileNames } from "../lib/fileNames.svelte";
  import { relativeTime } from "../lib/historyTime";
  import { t } from "../lib/i18n.svelte";
  import { LOCAL_SOURCE, openLocalSetup } from "../lib/localLibrary";
  import type { MenuItem } from "../lib/menu.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import type { ArtRef, TrackRef } from "../lib/refs";
  import { sources } from "../lib/sources.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { createTagFix } from "../lib/tagFix.svelte";
  import { albumNames } from "../lib/tagFixView";
  import { tagHealth } from "../lib/tagHealth.svelte";
  import {
    KIND_TEXT,
    SECTION_TEXT,
    canOpenEditor,
    editorTarget,
    evidenceText,
    fixLabel,
    groupBySection,
    issueKey,
    issueTitle,
    type SectionId,
  } from "../lib/tagHealthIssues";
  import type { Toasts } from "../lib/toasts.svelte";

  /// The tag health page (V2-D40): the issues of the Local library's tags, in sections by what
  /// they do to the library. A row shows what it is about (its cover, the values found and
  /// how many files have each), one action that leads (the one-click fix, worded as its change,
  /// *Tidy genres…*, or *Edit tags…*) and a menu with the rest. *Worth a look* holds hints,
  /// which are never counted. Labels, values and files' names are tag values: shown as text,
  /// never a key, an id or a log line.
  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  /// Rows rendered at first, and how many more each time the end of the list scrolls in. A
  /// messy library has thousands; only a window of them is ever in the DOM.
  const ROWS_FIRST = 100;
  const ROWS_MORE = 100;
  const IGNORED_FIRST = 25;
  /// Files an open row lists at first, and how many more each *Show more* adds.
  const FILES_FIRST = 20;
  const FILES_MORE = 50;
  /// Values a row shows; the rest are a number.
  const VALUES_SHOWN = 3;

  const store = tagHealth;
  const view = $derived(store.view);
  const report = $derived(store.report);
  const local = $derived(sources.get(LOCAL_SOURCE));
  const scanning = $derived(sources.activity(LOCAL_SOURCE).kind !== "none");

  const fix = createTagFix();
  const fileNames = createFileNames();
  const names = $derived(fileNames.names);

  let limit = $state(ROWS_FIRST);
  /// Sections folded shut.
  let folded = $state<Partial<Record<SectionId, boolean>>>({});
  /// Rows opened, by `issueKey`, with how many of their files are listed.
  let opened = $state<Record<string, number>>({});
  let ignoredOpen = $state(false);
  let ignoredLimit = $state(IGNORED_FIRST);
  /// Issues whose ignore or undo is in flight, by `issueKey`.
  let pending = $state<Record<string, boolean>>({});

  const sections = $derived(groupBySection(report?.issues ?? []));
  const hints = $derived(report?.hints ?? []);
  const fixable = $derived((report?.issues ?? []).filter((issue) => (issue.fix?.edits.length ?? 0) > 0));

  /// The sections with the rows inside the window (`limit` rows over all of them): the page
  /// grows as the reader scrolls, and a refresh keeps the rows' state.
  const windowed = $derived.by(() => {
    let left = limit;
    const out: { id: SectionId; total: number; rows: TagHealthIssue[] }[] = [];
    for (const section of sections) {
      if (left <= 0) break;
      const rows = folded[section.id] ? [] : section.issues.slice(0, left);
      left -= rows.length;
      out.push({ id: section.id, total: section.issues.length, rows });
    }
    return out;
  });
  const rowTotal = $derived(sections.reduce((sum, section) => sum + (folded[section.id] ? 0 : section.issues.length), 0));
  const complete = $derived(limit >= rowTotal);

  function loadMore() {
    if (!complete) limit += ROWS_MORE;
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
    for (const section of windowed) {
      for (const issue of section.rows) {
        const shownFiles = opened[issueKey(issue)] ?? 0;
        if (shownFiles > 0) wanted.push(...issue.files.slice(0, shownFiles));
      }
    }
    if (wanted.length > 0) untrack(() => void fileNames.load(wanted));
  });

  function fileName(ref: string): string {
    const name = names[ref];
    return name ? name : t("tagHealth.file.unknown");
  }

  /// Beside the title: who an album is by, else what kind of thing was found.
  function subtitle(issue: TagHealthIssue): string {
    if (issue.label === "") return t("tagHealth.fileCount", { count: issue.files.length });
    return issue.values.length === 0 && issue.artist ? issue.artist : t(KIND_TEXT[issue.kind].name);
  }

  function chips(issue: TagHealthIssue) {
    return issue.values.slice(0, VALUES_SHOWN).map((entry) => ({
      text: entry.value ?? t("tagHealth.value.notSet"),
      count: entry.count,
      keep: issue.fix?.value != null && entry.value?.trim() === issue.fix.value,
      unset: entry.value === null,
    }));
  }

  function openEditor(issue: TagHealthIssue) {
    const { refs, prefill } = editorTarget(issue);
    void tagEditor.open(refs, { prefill });
  }

  function rowMenu(issue: TagHealthIssue, leads: boolean): MenuItem[] {
    const items: MenuItem[] = [];
    if (leads && canOpenEditor(issue)) {
      items.push({ id: "edit", label: t("tagHealth.action.editTags"), icon: "pencil", run: () => openEditor(issue) });
    }
    items.push({
      id: "ignore",
      label: t("tagHealth.action.ignore"),
      icon: "eye-off",
      disabled: pending[issueKey(issue)],
      run: () => void setIgnored([issue], true),
    });
    return items;
  }

  const hintMenu = (): MenuItem[] => [
    { id: "ignore", label: t("tagHealth.action.ignore"), icon: "eye-off", run: () => void setIgnored(hints, true) },
  ];

  async function setIgnored(issues: readonly TagHealthIssue[], ignore: boolean) {
    for (const issue of issues) {
      const key = issueKey(issue);
      if (pending[key]) continue;
      pending[key] = true;
      try {
        // The backend answers with its change event; the store reads the report again from it.
        if (ignore) await store.ignore(issue);
        else await store.unignore(issue);
      } catch (failure) {
        toasts.show(errorMessage(failure), { severity: "error" });
        return;
      } finally {
        delete pending[key];
      }
    }
  }

  async function rescan() {
    try {
      await api.localRescan();
      toasts.show(t("sources.local.rescanning"), { severity: "success" });
    } catch (failure) {
      toasts.show(errorMessage(failure), { severity: "error" });
    }
  }

  /// The covers of the hint row: the first few albums'.
  const hintArt = $derived([...new Set(hints.flatMap((issue): ArtRef[] => issue.art.slice(0, 1)))]);

  // A fresh read on arrival (the boot read may be old); never inside a tracked scope.
  $effect(() => {
    untrack(() => void store.refresh());
  });

  // Files were saved (by the editor or a fix): the names read before are stale.
  $effect(() => tagEditor.onSaved(() => fileNames.clear()));
</script>

{#snippet hintSection()}
  <section class="section">
    <div class="head">
      <h3>{t("tagHealth.section.look")}</h3>
      <span class="aside">{t("tagHealth.section.lookAside")}</span>
    </div>
    <p class="help">{t("tagHealth.section.lookHelp")}</p>
    <div class="panel soft">
      <TagHealthRow
        title={t("tagHealth.compilations.found", { count: hints.length })}
        art={hintArt}
        values={albumNames(hints).slice(0, VALUES_SHOWN).map((text) => ({ text }))}
        more={Math.max(0, hints.length - VALUES_SHOWN)}
        menuItems={hintMenu}
      >
        {#snippet action(describedby)}
          <Button icon="check" aria-describedby={describedby} onclick={() => fix.openAll("compilations", hints)}>
            {t("tagHealth.compilations.open")}
          </Button>
        {/snippet}
      </TagHealthRow>
    </div>
  </section>
{/snippet}

<div class="health">
  <header class="page-head">
    <div class="title-block">
      <h2>{t("route.tagHealth")}</h2>
      {#if view === "ready" && report}
        <span class="summary">
          <span class="tnum">{t("tagHealth.summary", { count: report.count, tracks: report.tracks })}</span>
          <span class="when tnum"><Icon name="clock" size={13} />{relativeTime(report.computed_at / 1000, Date.now())}</span>
        </span>
      {/if}
    </div>
    {#if view === "ready" || view === "notChecked"}
      <Button compact={false} icon="refresh-cw" disabled={scanning} onclick={() => void rescan()}>
        {t("sources.local.rescan")}
      </Button>
    {/if}
    {#if view === "ready" && fixable.length > 1}
      <Button compact={false} variant="primary" icon="wrench" onclick={() => fix.openAll("review", fixable)}>
        {t("tagHealth.review.open", { count: fixable.length })}
      </Button>
    {/if}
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
    {/if}

    <div class="list">
      {#each windowed as section (section.id)}
        {@const text = SECTION_TEXT[section.id]}
        <section class="section">
          <div class="head">
            <h3>
              <button
                type="button"
                class="head-toggle"
                aria-expanded={!folded[section.id]}
                onclick={() => (folded[section.id] = !folded[section.id])}
              >
                {t(text.name)}
                <span class="head-count tnum">{section.total}</span>
                <span class="head-fold"><Icon name={folded[section.id] ? "chevron-right" : "chevron-down"} size={15} /></span>
              </button>
            </h3>
          </div>
          {#if !folded[section.id]}
            <p class="help">{t(text.help)}</p>
            <div class="panel">
              {#each section.rows as issue (issueKey(issue))}
                {@const shownFiles = opened[issueKey(issue)] ?? 0}
                {@const fixText = fixLabel(issue)}
                {@const leads = fixText !== null || issue.kind === "several_genres"}
                <TagHealthRow
                  title={issueTitle(issue)}
                  sub={subtitle(issue)}
                  art={issue.kind === "missing_cover" ? [] : issue.art}
                  values={chips(issue)}
                  more={Math.max(0, issue.values.length - VALUES_SHOWN)}
                  evidence={evidenceText(issue)}
                  open={shownFiles > 0}
                  onToggle={() => toggleRow(issue)}
                  menuItems={() => rowMenu(issue, leads)}
                >
                  {#snippet action(describedby)}
                    <!-- The one-click fix says what it changes. A long value is cut with an
                         ellipsis, the whole of it in the tooltip and the accessible name. -->
                    {#if fixText !== null}
                      <Button
                        variant="primary"
                        icon="wrench"
                        class="fix-now"
                        title={fixText}
                        aria-describedby={describedby}
                        onclick={() => fix.open(issue)}
                      >
                        <span class="fix-text">{fixText}</span>
                      </Button>
                    {:else if issue.kind === "several_genres"}
                      <Button variant="primary" icon="wrench" aria-describedby={describedby} onclick={() => fix.openTidy(issue)}>
                        {t("tagHealth.tidy.open")}
                      </Button>
                    {:else if canOpenEditor(issue)}
                      <Button icon="pencil" aria-describedby={describedby} onclick={() => openEditor(issue)}>
                        {t("tagHealth.action.editTags")}
                      </Button>
                    {/if}
                  {/snippet}
                  {#snippet detail()}
                    <p class="detail-help">{t(KIND_TEXT[issue.kind].help)}</p>
                    {#if issue.values.length > 0}
                      <p class="detail-head">{t("tagHealth.values.heading")}</p>
                      <ul class="values">
                        {#each issue.values as entry, index (index)}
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
                  {/snippet}
                </TagHealthRow>
              {/each}
            </div>
          {/if}
        </section>
      {/each}
      {#if !complete}
        <div class="sentinel" aria-hidden="true" use:endReached={{ key: limit, onEnd: loadMore }}></div>
      {:else if hints.length > 0}
        {@render hintSection()}
      {/if}
    </div>

    {#if report.ignored.length > 0}
      <section class="ignored">
        <h3>
          <button type="button" class="head-toggle" aria-expanded={ignoredOpen} onclick={() => (ignoredOpen = !ignoredOpen)}>
            {t("tagHealth.ignored.heading", { count: report.ignored.length })}
            <span class="head-fold"><Icon name={ignoredOpen ? "chevron-down" : "chevron-right"} size={15} /></span>
          </button>
        </h3>
        {#if ignoredOpen}
          <p class="help">{t("tagHealth.ignored.help")}</p>
          <ul class="ignored-list">
            {#each report.ignored.slice(0, ignoredLimit) as issue, index (issueKey(issue))}
              <li>
                <span class="ignored-text">
                  <span class="ignored-label" id={`tag-ignored-${index}`}>{issueTitle(issue)}</span>
                  {#if issue.label !== ""}<span class="muted">{t(KIND_TEXT[issue.kind].name)}</span>{/if}
                </span>
                <Button
                  icon="undo-2"
                  aria-describedby={`tag-ignored-${index}`}
                  disabled={pending[issueKey(issue)]}
                  onclick={() => void setIgnored([issue], false)}
                >
                  {t("common.undo")}
                </Button>
              </li>
            {/each}
          </ul>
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
    display: flex;
    flex-wrap: wrap;
    gap: 0 14px;
    color: color-mix(in srgb, var(--text) 62%, transparent);
    font-size: 14px;
  }
  .when {
    display: inline-flex;
    align-items: center;
    gap: 5px;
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
  /* Capped, so on a wide window each row's action sits by its album instead of across the
     page from it. The page's own buttons keep to the same edge. */
  .page-head,
  .list,
  .ignored {
    max-width: 960px;
  }
  .section {
    margin-top: 26px;
  }
  .section:first-child {
    margin-top: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 10px;
  }
  .head h3,
  .ignored h3 {
    margin: 0;
    font-size: 16px;
  }
  .head-toggle {
    display: inline-flex;
    align-items: center;
    gap: 9px;
    padding: 2px 0;
    color: var(--text);
    font: inherit;
    text-align: left;
  }
  .head-count {
    min-width: 22px;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
    text-align: center;
  }
  .head-fold {
    display: inline-flex;
    color: var(--text-muted);
    opacity: 0.7;
  }
  .head-toggle:hover .head-fold {
    opacity: 1;
  }
  .aside {
    color: var(--text-muted);
    font-size: 12px;
  }
  .help {
    margin: 2px 0 10px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .panel {
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
  }
  .panel > :global(.row + .row) {
    border-top: 1px solid var(--line);
  }
  /* A hint, not a problem: a dashed frame and no fill. */
  .panel.soft {
    border-style: dashed;
    border-color: color-mix(in srgb, var(--text) 20%, transparent);
    background: none;
  }
  /* The fix says its value; a long one (an album artist, a genre list) is cut, never the
     row's label. The whole text is the button's tooltip and accessible name. */
  .panel :global(.fix-now) {
    max-width: min(300px, 100%);
    min-width: 0;
  }
  .fix-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail-help {
    margin: 0;
    color: var(--text-muted);
    font-size: 13px;
  }
  .detail-head {
    margin: 8px 0 4px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .values,
  .file-list,
  .ignored-list {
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
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }
  .ignored-list li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 5px 0;
  }
  .ignored-text {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
    font-size: 12px;
  }
  .ignored-label {
    min-width: 0;
    overflow: hidden;
    font-size: 13.5px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sentinel {
    height: 1px;
  }
</style>
