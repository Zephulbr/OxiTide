<script lang="ts">
  import { t } from "../i18n.svelte";
  import { failureText, jobErrorText } from "../tagFailure";
  import { FILES_MORE, type TagFix } from "../tagFix.svelte";
  import { describeChange, sharedChange } from "../tagHealthIssues";
  import DialogFooter from "./DialogFooter.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import Button from "./settings/Button.svelte";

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
  <Modal title={t("tagHealth.fix.title")} form width={600} onclose={() => fix.close()}>
    <div class="fix">
      {#if phase === "report"}
        <div class="scroll">
          <p class="summary" role="status">
            {#if failedCount === 0}
              {t("tagEditor.report.allSaved", { count: savedCount })}
            {:else}
              {t("tagEditor.report.summary", { saved: savedCount, failed: failedCount })}
            {/if}
          </p>
          {#if fix.jobError !== ""}
            <p class="note error" role="alert">{jobErrorText(fix.jobError)}</p>
          {/if}
          {#if failedCount > 0}
            <ul class="rows">
              {#each fix.failed as failure (failure.ref)}
                <li>
                  <span class="file">{fileName(failure.ref)}</span>
                  <span class="why">{failureText(failure)}</span>
                  {#if failure.restorable}
                    <button
                      type="button"
                      class="quiet"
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
        </div>
        <DialogFooter>
          {#if retryable}
            <Button compact={false} icon="refresh-cw" onclick={() => void fix.retry()}>{t("tagEditor.retryFailed")}</Button>
          {/if}
          <Button compact={false} variant="primary" onclick={() => fix.close()}>{t("common.close")}</Button>
        </DialogFooter>
      {:else}
        <div class="scroll">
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

          <ul class="rows files" class:names={shared !== null}>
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
            <button type="button" class="quiet more" onclick={() => fix.showMore()} disabled={saving}>
              {t("tagHealth.showMore", { count: Math.min(edits.length - listed.length, FILES_MORE) })}
            </button>
          {/if}
          {#if skipped > 0}
            <p class="note muted">{t("tagHealth.fix.skipped", { count: skipped })}</p>
          {/if}
        </div>

        <DialogFooter>
          {#snippet status()}
            {#if saving && fix.progress}
              <p role="status" aria-live="polite">
                {fix.progress.waiting
                  ? t("tagEditor.waiting")
                  : t("tagEditor.saving", {
                      done: Math.min(fix.progress.done + 1, fix.progress.total),
                      total: fix.progress.total,
                    })}
              </p>
            {:else if fix.jobError !== ""}
              <p class="error" role="alert">{jobErrorText(fix.jobError)}</p>
            {/if}
          {/snippet}
          <Button compact={false} onclick={() => fix.close()} disabled={saving}>{t("common.cancel")}</Button>
          <Button
            compact={false}
            variant="primary"
            icon="wrench"
            onclick={() => void fix.apply()}
            disabled={saving || edits.length === 0}
          >
            {t("tagHealth.fix.apply")}
          </Button>
        </DialogFooter>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  /* The form modal: the title and the footer stay put, the change list scrolls between. */
  .fix {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .scroll {
    flex: 1 1 auto;
    min-height: 0;
    margin-right: -8px;
    padding-right: 8px;
    overflow-x: hidden;
    overflow-y: auto;
  }
  .intro {
    margin: 0;
    line-height: 1.45;
  }
  .subject {
    margin: 4px 0 0;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .summary {
    margin: 0 0 10px;
    font-weight: 600;
  }
  h3 {
    margin: 18px 0 8px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .change {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 6px 14px;
    margin: 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    font-size: 13px;
  }
  .change dt {
    color: var(--text-muted);
  }
  .change dd {
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  /* The files: one row each, the file on the left and its own change on the right. */
  .rows {
    margin: 0;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    list-style: none;
    font-size: 13px;
  }
  .rows.names {
    margin-top: 10px;
  }
  .rows li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 12px;
    min-height: 36px;
    padding: 7px 12px;
  }
  .rows li + li {
    border-top: 1px solid var(--line);
  }
  .rows li:nth-child(even) {
    background: color-mix(in srgb, var(--surface-2) 55%, transparent);
  }
  .file {
    flex: 1 1 auto;
    min-width: 0;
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
    justify-content: flex-end;
    gap: 0 14px;
    margin-left: auto;
    font-size: 12px;
  }
  .own-label {
    color: var(--text-muted);
  }
  .own-value {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .note {
    margin: 10px 0 0;
    font-size: 12px;
  }
  .error {
    color: var(--danger);
  }
  .quiet {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 12px;
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  .quiet:hover:not(:disabled) {
    background: var(--surface-2);
    color: var(--text);
  }
  .more {
    margin-top: 8px;
  }
</style>

