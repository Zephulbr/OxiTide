<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type TagHealthIssue } from "../lib/api";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import TagBench from "../lib/components/TagBench.svelte";
  import TagFixDialog from "../lib/components/TagFixDialog.svelte";
  import TagHealthRow from "../lib/components/TagHealthRow.svelte";
  import { endReached } from "../lib/endReached";
  import { errorMessage } from "../lib/errors";
  import { relativeTime } from "../lib/historyTime";
  import { t } from "../lib/i18n.svelte";
  import { LOCAL_SOURCE, openLocalSetup } from "../lib/localLibrary";
  import type { MenuItem } from "../lib/menu.svelte";
  import type { Nav } from "../lib/nav.svelte";
  import type { ArtRef } from "../lib/refs";
  import { sources } from "../lib/sources.svelte";
  import { ALBUMS_KEY, createTagBench } from "../lib/tagBench.svelte";
  import { tagEditor } from "../lib/tagEditor.svelte";
  import { createTagFix } from "../lib/tagFix.svelte";
  import { albumNames } from "../lib/tagFixView";
  import { tagHealth } from "../lib/tagHealth.svelte";
  import {
    KIND_TEXT,
    SECTION_TEXT,
    canOpenEditor,
    editorTarget,
    groupBySection,
    issueKey,
    issueTitle,
    rowChange,
    rowFiles,
    type SectionId,
  } from "../lib/tagHealthIssues";
  import type { Toasts } from "../lib/toasts.svelte";

  /// The tag health page (V2-D40): the issues of the Local library's tags, in sections by what
  /// they do to the library. A closed row shows its change (old value, new value, how many
  /// files); a click opens it, one at a time, on the picker and the songs it changes
  /// (`TagBench`), with the button that writes in its head. *Worth a look* holds hints, which are
  /// never counted. Labels, values and files' names are tag values: shown as text, never a key,
  /// an id or a log line.
  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  /// Rows rendered at first, and how many more each time the end of the list scrolls in. A
  /// messy library has thousands; only a window of them is ever in the DOM.
  const ROWS_FIRST = 100;
  const ROWS_MORE = 100;
  const IGNORED_FIRST = 25;
  /// Albums the compilations' row names; the rest are a number.
  const NAMES_SHOWN = 2;

  const store = tagHealth;
  const view = $derived(store.view);
  const report = $derived(store.report);
  const local = $derived(sources.get(LOCAL_SOURCE));
  const scanning = $derived(sources.activity(LOCAL_SOURCE).kind !== "none");

  const fix = createTagFix();
  const bench = createTagBench();

  let limit = $state(ROWS_FIRST);
  /// Sections folded shut.
  let folded = $state<Partial<Record<SectionId, boolean>>>({});
  /// Rows whose files were just written, by their key, with how many: they say so until the
  /// check has run again.
  let done = $state<Record<string, number>>({});
  let ignoredOpen = $state(false);
  let ignoredLimit = $state(IGNORED_FIRST);
  /// Issues whose ignore or undo is in flight, by `issueKey`.
  let pending = $state<Record<string, boolean>>({});

  const sections = $derived(groupBySection(report?.issues ?? []));
  const hints = $derived(report?.hints ?? []);
  /// The likely compilations share one row; any other hint has its own.
  const albums = $derived(hints.filter((issue) => issue.kind === "maybe_compilation"));
  const otherHints = $derived(hints.filter((issue) => issue.kind !== "maybe_compilation"));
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

  /// Opens a row, or closes it when it is the open one; not while a job writes the open one's.
  function toggleRow(key: string, open: () => void) {
    if (fix.writing) return;
    fix.clearError();
    if (bench.key === key) bench.close();
    else open();
  }

  /// Small print: what kind of thing it is, and who an album is by. The kind stands alone when
  /// the title is the kind.
  function subtitle(issue: TagHealthIssue): string {
    const kind = issue.label === "" ? "" : t(KIND_TEXT[issue.kind].name);
    return [kind, issue.artist ?? ""].filter((part) => part !== "").join(" · ");
  }

  /// The open row's small print: what the problem is about.
  function about(issue: TagHealthIssue): string {
    if (issue.label === "") return t("tagHealth.fileCount", { count: issue.files.length });
    return [issue.label, issue.artist ?? ""].filter((part) => part !== "").join(" · ");
  }

  /// The button that writes says how much it writes, since nothing asks again.
  const applyText = $derived.by(() => {
    if (fix.writing) {
      const { progress } = fix;
      if (!progress || progress.waiting) return t("tagEditor.waiting");
      return t("tagEditor.saving", { done: Math.min(progress.done + 1, progress.total), total: progress.total });
    }
    if (wantsImage) return t("tagHealth.cover.choose");
    if (bench.mode === "albums") return t("tagHealth.compilations.apply", { count: bench.ticked });
    // Before anything is chosen, how many it would be.
    return t("tagHealth.bench.apply", { count: bench.edits.length || bench.ticked });
  });
  /// A cover with no image in the folder and none chosen yet: the button asks for one.
  const wantsImage = $derived(bench.mode === "cover" && bench.choice.cover === "file" && bench.choice.picked === null);

  async function apply(event: MouseEvent) {
    if (wantsImage) {
      await pickImage();
      return;
    }
    const row = (event.currentTarget as HTMLElement).closest(".row");
    const { key, edits, now } = bench;
    const count = edits.length;
    if (!(await fix.write(edits, now))) return;
    done[key] = count;
    if (bench.key === key) bench.close();
    // The button is gone with the open row: the focus stays on the row.
    await tick();
    row?.querySelector<HTMLElement>(".row-main")?.focus();
  }

  async function pickImage() {
    try {
      await bench.pickImage();
    } catch (failure) {
      toasts.show(errorMessage(failure), { severity: "error" });
    }
  }

  function openEditor(issue: TagHealthIssue) {
    const { refs, prefill } = editorTarget(issue);
    void tagEditor.open(refs, { prefill });
  }

  function rowMenu(issue: TagHealthIssue): MenuItem[] {
    const items: MenuItem[] = [];
    if (canOpenEditor(issue)) {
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
    { id: "ignore", label: t("tagHealth.action.ignore"), icon: "eye-off", run: () => void setIgnored(albums, true) },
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

  /// The covers of the compilations' row: the first few albums'.
  const albumArt = $derived([...new Set(albums.flatMap((issue): ArtRef[] => issue.art.slice(0, 1)))]);

  // A fresh read on arrival (the boot read may be old); never inside a tracked scope.
  $effect(() => {
    untrack(() => void store.refresh());
  });

  // The check ran again: what was just done is in its answer, and the open row takes the new one.
  let seen = 0;
  $effect(() => {
    if (!report) return;
    const { computed_at } = report;
    const issues = [...report.issues, ...otherHints];
    const compilations = albums;
    untrack(() => {
      if (computed_at !== seen) done = {};
      seen = computed_at;
      if (!fix.writing) void bench.sync(issues, compilations);
    });
  });
</script>

{#snippet applyButton()}
  {#if bench.mode !== "locked"}
    <Button
      compact={false}
      variant="primary"
      disabled={fix.writing || !bench.loaded || (bench.edits.length === 0 && !wantsImage)}
      onclick={(event) => void apply(event)}
    >
      {applyText}
    </Button>
  {/if}
{/snippet}

{#snippet openDetail()}
  <TagBench {bench} {fix} onImage={() => void pickImage()} />
{/snippet}

{#snippet issueRow(issue: TagHealthIssue)}
  {@const key = issueKey(issue)}
  <TagHealthRow
    title={issueTitle(issue)}
    sub={subtitle(issue)}
    problem={t(KIND_TEXT[issue.kind].name)}
    about={about(issue)}
    help={t(KIND_TEXT[issue.kind].help)}
    art={issue.kind === "missing_cover" ? [] : issue.art}
    change={rowChange(issue)}
    count={t("tagHealth.fileCount", { count: rowFiles(issue) })}
    done={key in done ? t("tagEditor.report.allSaved", { count: done[key] }) : ""}
    open={bench.key === key}
    onToggle={() => toggleRow(key, () => void bench.open(issue))}
    menuItems={() => rowMenu(issue)}
    action={applyButton}
    detail={openDetail}
  />
{/snippet}

{#snippet hintSection()}
  <section class="section">
    <div class="head">
      <h3>{t("tagHealth.section.look")}</h3>
      <span class="aside">{t("tagHealth.section.lookAside")}</span>
    </div>
    <div class="panel soft">
      {#each otherHints as issue (issueKey(issue))}
        {@render issueRow(issue)}
      {/each}
      {#if albums.length > 0}
        <TagHealthRow
          title={t("tagHealth.compilations.found", { count: albums.length })}
          art={albumArt}
          change={{ from: albumNames(albums).slice(0, NAMES_SHOWN), more: Math.max(0, albums.length - NAMES_SHOWN) }}
          done={ALBUMS_KEY in done ? t("tagEditor.report.allSaved", { count: done[ALBUMS_KEY] }) : ""}
          open={bench.key === ALBUMS_KEY}
          onToggle={() => toggleRow(ALBUMS_KEY, () => bench.openAlbums(albums))}
          menuItems={hintMenu}
          action={applyButton}
          detail={openDetail}
        />
      {/if}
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
      <Button compact={false} variant="primary" icon="wrench" onclick={() => fix.openAll(fixable)}>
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
        <section class="section">
          <div class="head">
            <h3>
              <button
                type="button"
                class="head-toggle"
                aria-expanded={!folded[section.id]}
                onclick={() => (folded[section.id] = !folded[section.id])}
              >
                {t(SECTION_TEXT[section.id])}
                <span class="head-count tnum">{section.total}</span>
                <span class="head-fold"><Icon name={folded[section.id] ? "chevron-right" : "chevron-down"} size={15} /></span>
              </button>
            </h3>
          </div>
          {#if !folded[section.id]}
            <div class="panel">
              {#each section.rows as issue (issueKey(issue))}
                {@render issueRow(issue)}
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
<div class="sr-only" role="status">{Object.keys(done).length > 0 ? t("tagEditor.report.allSaved", { count: Object.values(done)[0] }) : ""}</div>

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
    margin-bottom: 8px;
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
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .ignored-list {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 13px;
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
