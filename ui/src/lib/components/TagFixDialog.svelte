<script lang="ts">
  import { t } from "../i18n.svelte";
  import { failureText, jobErrorText } from "../tagFailure";
  import type { TagFix } from "../tagFix.svelte";
  import { fileName } from "../tagFixView";
  import DialogFooter from "./DialogFooter.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import Button from "./settings/Button.svelte";
  import TagFixAlbums from "./TagFixAlbums.svelte";
  import TagFixChecklist from "./TagFixChecklist.svelte";
  import TidyGenres from "./TidyGenres.svelte";

  /// The tag health dialog (V2-D40): the exact change first, then the job's progress and
  /// report. The state is `createTagFix` (`lib/tagFix.svelte.ts`), which says what its modes
  /// are; the words for a failure are the tag editor's (`lib/tagFailure.ts`). What the files are
  /// called here (a title, a file name) is a tag value: shown as text only.
  let { fix }: { fix: TagFix } = $props();

  const phase = $derived(fix.phase);
  const saving = $derived(phase === "saving");
  const files = $derived(fix.edits.length);
  const savedCount = $derived(fix.saved.length);
  const failedCount = $derived(fix.failed.length);
  const retryable = $derived(fix.failed.some((failure) => !failure.restorable));

  const text = $derived.by((): { title: string; intro: string; apply: string; icon: IconName } => {
    switch (fix.mode) {
      case "review":
        return {
          title: t("tagHealth.review.title"),
          intro: t("tagHealth.fix.intro", { count: files }),
          apply: t("tagHealth.review.apply", { count: fix.tickedCount }),
          icon: "wrench",
        };
      case "compilations":
        return {
          title: t("tagHealth.compilations.title"),
          intro: t("tagHealth.compilations.intro"),
          apply: t("tagHealth.compilations.apply", { count: fix.tickedCount }),
          icon: "check",
        };
      case "tidy":
        return {
          title: t("tagHealth.tidy.title"),
          intro: t("tagHealth.tidy.intro"),
          apply: t("tagHealth.tidy.apply", { count: files }),
          icon: "check",
        };
      default:
        return {
          title: t("tagHealth.fix.title"),
          intro: t("tagHealth.fix.intro", { count: files }),
          apply: t("tagHealth.fix.apply"),
          icon: "wrench",
        };
    }
  });

  function restoreText(code: string): string {
    return code === "original_exists" ? t("tagEditor.restoreExists") : t("tagEditor.restoreFailed");
  }
</script>

{#if phase !== "closed"}
  <Modal title={text.title} form width={620} icon={text.icon} onclose={() => fix.close()}>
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
                  <span class="file">{fileName(failure.ref, fix.now)}</span>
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
          <p class="intro">{text.intro}</p>
          {#if fix.mode === "tidy"}
            <TidyGenres {fix} />
          {:else if fix.mode === "fix"}
            <TagFixAlbums {fix} />
          {:else}
            <TagFixChecklist {fix} />
          {/if}
          {#if fix.skipped > 0}
            <p class="note muted">{t("tagHealth.fix.skipped", { count: fix.skipped })}</p>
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
            icon={text.icon}
            onclick={() => void fix.apply()}
            disabled={saving || files === 0}
          >
            {text.apply}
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
  .summary {
    margin: 0 0 10px;
    font-weight: 600;
  }
  .rows {
    margin: 0;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    list-style: none;
    font-size: 13px;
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
</style>
