<script lang="ts">
  import { t } from "../i18n.svelte";
  import { failureText, jobErrorText } from "../tagFailure";
  import { FILES_MORE, type TagFix } from "../tagFix.svelte";
  import { describeChange, sharedChange } from "../tagHealthIssues";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";

  /// The one-click fix of a tag health issue (V2-D40): the exact change first, then the job's
  /// progress and report. The state is `createTagFix` (`lib/tagFix.svelte.ts`); the words for a
  /// failure are the tag editor's (`lib/tagFailure.ts`). What the files are called here (a title,
  /// a file name) is a tag value: shown as text only.
  let { fix }: { fix: TagFix } = $props();

  const phase = $derived(fix.phase);
  const saving = $derived(phase === "saving");
  const edits = $derived(fix.edits);
  const shared = $derived(sharedChange(edits));
  const listed = $derived(edits.slice(0, fix.shown));
  const skipped = $derived(fix.issue?.fix?.skipped_meta ?? 0);
  const savedCount = $derived(fix.saved.length);
  const failedCount = $derived(fix.failed.length);
  const retryable = $derived(fix.failed.some((failure) => !failure.restorable));

  function fileName(ref: string): string {
    const name = fix.names[ref];
    return name ? name : t("tagHealth.file.unknown");
  }

  function restoreText(code: string): string {
    return code === "original_exists" ? t("tagEditor.restoreExists") : t("tagEditor.restoreFailed");
  }
</script>

{#if phase !== "closed"}
  <Modal title={t("tagHealth.fix.title")} onclose={() => fix.close()}>
    <div class="fix">
      {#if phase === "report"}
        <p class="summary" role="status">
          {#if failedCount === 0}
            {t("tagEditor.report.allSaved", { count: savedCount })}
          {:else}
            {t("tagEditor.report.summary", { saved: savedCount, failed: failedCount })}
          {/if}
        </p>
        {#if fix.jobError !== ""}
          <p class="status error" role="alert">{jobErrorText(fix.jobError)}</p>
        {/if}
        {#if failedCount > 0}
          <ul class="files failures">
            {#each fix.failed as failure (failure.ref)}
              <li>
                <span class="file">{fileName(failure.ref)}</span>
                <span class="why">{failureText(failure)}</span>
                {#if failure.restorable}
                  <button
                    type="button"
                    onclick={() => void fix.restore(failure.ref)}
                    disabled={fix.restoring !== ""}
                    aria-busy={fix.restoring === failure.ref}
                  >
                    <Icon name="undo-2" size={14} />{t("tagEditor.restore")}
                  </button>
                  {#if fix.restoreErrors[failure.ref]}
                    <span class="why error" role="alert">{restoreText(fix.restoreErrors[failure.ref])}</span>
                  {/if}
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
        <p class="actions">
          {#if retryable}
            <button type="button" onclick={() => void fix.retry()}>
              <Icon name="refresh-cw" size={14} />{t("tagEditor.retryFailed")}
            </button>
          {/if}
          <button type="button" onclick={() => fix.close()}>{t("common.close")}</button>
        </p>
      {:else}
        <p class="intro">{t("tagHealth.fix.intro", { count: edits.length })}</p>
        {#if fix.issue}<p class="subject">{fix.issue.label}</p>{/if}

        {#if shared !== null}
          <h3>{t("tagHealth.fix.change")}</h3>
          <dl class="change">
            {#each shared as line (line.field)}
              <dt>{line.label}</dt>
              <dd>{line.value}</dd>
            {/each}
          </dl>
        {:else}
          <h3>{t("tagHealth.fix.perFile")}</h3>
        {/if}

        <ul class="files">
          {#each listed as edit (edit.ref)}
            <li>
              <span class="file">{fileName(edit.ref)}</span>
              {#if shared === null}
                <span class="own">
                  {#each describeChange(edit.change) as line (line.field)}
                    <span class="own-field"><span class="own-label">{line.label}</span> <span class="own-value">{line.value}</span></span>
                  {/each}
                </span>
              {/if}
            </li>
          {/each}
        </ul>
        {#if edits.length > listed.length}
          <button type="button" class="more" onclick={() => fix.showMore()} disabled={saving}>
            {t("tagHealth.showMore", { count: Math.min(edits.length - listed.length, FILES_MORE) })}
          </button>
        {/if}
        {#if skipped > 0}
          <p class="status muted">{t("tagHealth.fix.skipped", { count: skipped })}</p>
        {/if}

        {#if saving && fix.progress}
          <p class="status" role="status" aria-live="polite">
            {fix.progress.waiting
              ? t("tagEditor.waiting")
              : t("tagEditor.saving", {
                  done: Math.min(fix.progress.done + 1, fix.progress.total),
                  total: fix.progress.total,
                })}
          </p>
        {:else if fix.jobError !== ""}
          <p class="status error" role="alert">{jobErrorText(fix.jobError)}</p>
        {/if}

        <p class="actions">
          <button type="button" onclick={() => fix.close()} disabled={saving}>{t("common.cancel")}</button>
          <button type="button" class="primary" onclick={() => void fix.apply()} disabled={saving || edits.length === 0}>
            {t("tagHealth.fix.apply")}
          </button>
        </p>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .fix {
    width: min(560px, 86vw);
  }
  .intro,
  .subject,
  .status,
  .summary {
    margin: 0 0 8px;
  }
  .subject {
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .summary {
    font-weight: 600;
  }
  h3 {
    margin: 12px 0 6px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .change {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 12px;
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
  }
  .change dt {
    color: var(--text-muted);
  }
  .change dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .files {
    max-height: 200px;
    margin: 8px 0 0;
    padding: 0;
    overflow: auto;
    list-style: none;
    font-size: 13px;
  }
  .files li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 10px;
    padding: 3px 0;
  }
  .file {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .why {
    color: var(--text-muted);
    font-size: 12px;
  }
  /* A file's own change: each field is a label and its value, spaced by CSS (the label is a
     translated message and the value a tag, so nothing is joined into one string). */
  .own {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 0 12px;
    font-size: 12px;
  }
  .own-label {
    color: var(--text-muted);
  }
  .status {
    font-size: 12px;
  }
  .error {
    color: var(--danger);
  }
  .more {
    margin-top: 6px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .more:hover {
    color: var(--text);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin: 14px 0 0;
  }
  .actions button,
  .failures button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .primary {
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    color: var(--accent);
  }
  .primary:disabled {
    opacity: 0.5;
  }
</style>
