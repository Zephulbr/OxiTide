<script lang="ts">
  // The update sheet (update flow spec UF-D8, UF-D14, UF-D15): review a found
  // update and act on it, What's new after an update, or every release's
  // notes. It is the only confirmation an install has: opening it, pressing
  // Update now, then Restart now (or After this track).
  import { api } from "../api";
  import { i18n, t } from "../i18n.svelte";
  import { historyUpTo, releaseUrl, RELEASES_URL } from "../releaseNotes";
  import type { Updates } from "../updates.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import InlineText from "./InlineText.svelte";
  import Modal from "./Modal.svelte";
  import ReleaseNotesList from "./ReleaseNotesList.svelte";
  import Button from "./settings/Button.svelte";
  import Notice from "./settings/Notice.svelte";

  let { updates }: { updates: Updates } = $props();

  const info = $derived(updates.info);

  /// "2.0.0" → "2.0" for the greeting after a major update.
  function shortVersion(version: string): string {
    return version.split(".").slice(0, 2).join(".");
  }

  const title = $derived.by(() => {
    if (updates.sheet === "review" && info) return t("updates.sheetTitle", { version: info.version });
    if (updates.sheet === "whatsnew" && updates.whatsNew) {
      const view = updates.whatsNew;
      return view.major
        ? t("updates.welcomeTitle", { version: shortVersion(view.version) })
        : t("updates.whatsNewTitle", { version: view.version });
    }
    return t("updates.releaseNotes");
  });

  const icon = $derived<IconName>(
    updates.sheet === "review" ? "circle-arrow-up" : updates.sheet === "whatsnew" ? "sparkles" : "scroll-text",
  );

  /// Every "Before you update" between the installed version and the offer.
  const warnings = $derived(info ? info.changelog.flatMap((entry) => entry.before) : []);

  const history = $derived(updates.sheet === "history" ? historyUpTo(updates.current) : []);

  const megabytes = $derived(
    new Intl.NumberFormat(i18n.locale, { style: "unit", unit: "megabyte", maximumFractionDigits: 1 }),
  );

  const sizeLine = $derived.by(() => {
    const p = updates.progress;
    if (!p) return "";
    const done = megabytes.format(p.downloaded / 1_000_000);
    return p.total ? t("updates.size", { done, total: megabytes.format(p.total / 1_000_000) }) : done;
  });

  function external(event: MouseEvent, url: string) {
    event.preventDefault();
    void api.openExternal(url).catch(() => {});
  }
</script>

{#if updates.sheet}
  <Modal {title} {icon} wide onclose={() => updates.close()}>
    <div class="body">
      {#if updates.sheet === "review" && info}
        {#each warnings as warning, i (i)}
          <Notice kind="warning"><strong>{t("updates.beforeYouUpdate")}</strong> <InlineText text={warning} /></Notice>
        {/each}
        {#if info.changelog.length > 0}
          <ReleaseNotesList entries={info.changelog} tag={t("updates.tag.new")} />
        {:else if info.notes}
          <p class="plain">{info.notes}</p>
        {:else}
          <p class="empty">{t("updates.noNotes")}</p>
        {/if}
      {:else if updates.sheet === "whatsnew" && updates.whatsNew}
        <ReleaseNotesList entries={updates.whatsNew.entries} tag={t("updates.tag.thisVersion")} />
      {:else if updates.sheet === "history"}
        {#if history.length > 0}
          <ReleaseNotesList entries={history} tag={t("updates.tag.installed")} tagMuted />
        {:else}
          <p class="empty">{t("updates.noNotes")}</p>
        {/if}
      {/if}
    </div>

    <footer>
      {#if updates.sheet === "review" && info}
        {#if updates.error}
          <div class="error"><Notice kind="warning">{updates.error}</Notice></div>
        {/if}
        {#if updates.phase === "downloading"}
          <div class="dl-line">
            <span>{t("updates.badge.downloading", { version: info.version })}</span>
            <span class="size">{sizeLine}</span>
          </div>
          <progress
            max="1"
            value={updates.fraction ?? undefined}
            aria-label={t("updates.download")}
          ></progress>
        {:else if updates.phase === "ready" || updates.phase === "scheduled" || updates.phase === "installing"}
          <p class="note"><Icon name="info" size={14} /><span>{t("updates.note.ready")}</span></p>
        {:else}
          <p class="note"><Icon name="info" size={14} /><span>{t("updates.note.available")}</span></p>
        {/if}
        <div class="row">
          <a class="link" href={releaseUrl(info.version)} onclick={(e) => external(e, releaseUrl(info.version))}>
            {t("updates.notesOnGitHub")}<Icon name="external-link" size={13} />
          </a>
          <div class="actions">
            {#if updates.phase === "downloading"}
              <Button onclick={() => updates.cancelDownload()}>{t("common.cancel")}</Button>
              <Button variant="primary" onclick={() => updates.close()}>{t("updates.keepListening")}</Button>
            {:else if updates.phase === "ready" || updates.phase === "scheduled" || updates.phase === "installing"}
              <Button class="quiet" onclick={() => updates.close()}>{t("updates.later")}</Button>
              {#if updates.phase === "scheduled"}
                <Button icon="clock" onclick={() => updates.disarm()}>{t("updates.dontRestart")}</Button>
              {:else if updates.canFinishTrack}
                <Button icon="clock" onclick={() => updates.armAfterTrack()}>{t("updates.afterThisTrack")}</Button>
              {/if}
              <Button
                variant="primary"
                icon="rotate-cw"
                disabled={updates.phase === "installing"}
                onclick={() => void updates.restartNow()}
              >{t("updates.restartNow")}</Button>
            {:else}
              {#if !info.skipped}
                <Button class="quiet" onclick={() => void updates.skip()}>{t("updates.skipVersion")}</Button>
              {/if}
              <Button onclick={() => updates.close()}>{t("updates.later")}</Button>
              <Button variant="primary" icon="download" onclick={() => void updates.download()}>
                {t("updates.updateNow")}
              </Button>
            {/if}
          </div>
        </div>
      {:else if updates.sheet === "whatsnew"}
        <div class="row">
          <button class="link" onclick={() => updates.openHistory()}>
            <Icon name="scroll-text" size={14} />{t("updates.allReleaseNotes")}
          </button>
          <div class="actions">
            <Button variant="primary" onclick={() => updates.close()}>{t("updates.gotIt")}</Button>
          </div>
        </div>
      {:else}
        <div class="row">
          <a class="link" href={RELEASES_URL} onclick={(e) => external(e, RELEASES_URL)}>
            {t("updates.allReleases")}<Icon name="external-link" size={13} />
          </a>
          <div class="actions">
            <Button onclick={() => updates.close()}>{t("common.close")}</Button>
          </div>
        </div>
      {/if}
    </footer>
  </Modal>
{/if}

<style>
  .body {
    flex: 1 1 auto;
    min-height: 0;
    margin: 0 -16px;
    padding: 0 16px 4px;
    overflow: auto;
    scrollbar-width: thin;
  }
  footer {
    flex: none;
    margin: 0 -16px -16px;
    padding: 12px 16px 14px;
    border-top: 1px solid var(--line);
  }
  .note {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .note :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .dl-line {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 7px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  progress {
    display: block;
    width: 100%;
    height: 6px;
    margin-bottom: 12px;
    accent-color: var(--accent);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-left: auto;
  }
  .actions :global(.quiet) {
    border-color: transparent;
    background: transparent;
    color: var(--text-muted);
  }
  .actions :global(.quiet:hover:not(:disabled)) {
    background: var(--surface-2);
    color: var(--text);
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    text-decoration: none;
  }
  .link:hover {
    color: var(--text);
  }
  .plain {
    margin: 8px 0 12px;
    white-space: pre-wrap;
  }
  .empty {
    margin: 8px 0 12px;
    color: var(--text-muted);
  }
  .error :global(.notice) {
    margin-bottom: 10px;
  }
</style>
