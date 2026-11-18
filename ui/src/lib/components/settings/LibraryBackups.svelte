<script lang="ts">
  import { untrack } from "svelte";
  import { api, type BackupSetDto } from "../../api";
  import { errorMessage } from "../../errors";
  import { i18n, t } from "../../i18n.svelte";
  import { libraryErrorMessage } from "../../localLibrary";
  import { backupReasonKey } from "../../sourceSettings";
  import Loading from "../Loading.svelte";
  import Modal from "../Modal.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";
  import SettingsSection from "./SettingsSection.svelte";

  /// Library backups (V2-D31), in Storage: the sets newest first, each with its date, reason,
  /// counts and app version. An unreadable set says why and has no *Restore*. Restoring
  /// replaces the library and restarts the app, so the dialog stays busy until then.
  let sets = $state<BackupSetDto[] | null>(null);
  let loadError = $state("");
  let target = $state<BackupSetDto | null>(null);
  let stateFiles = $state(false);
  let restoring = $state(false);
  let restoreError = $state("");

  async function load() {
    try {
      sets = await api.libraryBackups();
      loadError = "";
    } catch (e) {
      loadError = libraryErrorMessage(errorMessage(e));
    }
  }

  $effect(() => {
    untrack(() => void load());
  });

  function formatWhen(value: string | null): string {
    if (value === null) return t("settings.backups.unknownWhen");
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return value;
    return new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeStyle: "short" }).format(date);
  }

  function openRestore(set: BackupSetDto) {
    target = set;
    stateFiles = false;
    restoreError = "";
  }

  /// Escape and a click outside do not close a restore that is running.
  function closeRestore() {
    if (!restoring) target = null;
  }

  async function restore() {
    if (target === null) return;
    restoring = true;
    restoreError = "";
    try {
      // The app restarts once the restore is done, so the call does not answer on success.
      await api.libraryRestore(target.name, stateFiles);
    } catch (e) {
      restoreError = libraryErrorMessage(errorMessage(e));
      restoring = false;
    }
  }
</script>

<SettingsSection
  id="library-backups"
  title={t("settings.section.libraryBackups")}
  description={t("settings.libraryBackups.description")}
  icon="database"
>
  {#if sets === null}
    {#if loadError}<Notice kind="warning">{loadError}</Notice>{:else}<Loading />{/if}
  {:else if sets.length === 0}
    <p class="empty">{t("settings.backups.empty")}</p>
  {:else}
    <ul class="sets">
      {#each sets as set (set.name)}
        <li class="set" class:unreadable={!set.readable}>
          <div class="text">
            <span class="when">{formatWhen(set.created_at)}</span>
            <span class="reason">{t(backupReasonKey(set.reason))}</span>
            {#if set.readable && set.counts}
              <span class="meta">
                {t("settings.backups.counts", {
                  favorites: set.counts.favorites,
                  playlists: set.counts.playlists,
                  entries: set.counts.playlist_entries,
                })}
              </span>
            {/if}
            {#if set.readable && set.app_version}
              <span class="meta">{t("settings.backups.version", { version: set.app_version })}</span>
            {/if}
            {#if !set.readable}
              <span class="problem">{t("settings.backups.unreadable", { problem: set.problem ?? t("settings.backups.unknownProblem") })}</span>
            {/if}
          </div>
          {#if set.readable}
            <Button onclick={() => openRestore(set)}>{t("settings.backups.restore")}</Button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</SettingsSection>

{#if target !== null}
  <Modal title={t("settings.backups.restoreTitle")} onclose={closeRestore}>
    <p class="message">{t("settings.backups.restoreMessage", { when: formatWhen(target.created_at) })}</p>
    <label class="opt">
      <input type="checkbox" bind:checked={stateFiles} disabled={restoring} />
      {t("settings.backups.restoreState")}
    </label>
    {#if restoreError}<Notice kind="warning">{restoreError}</Notice>{/if}
    {#if restoring}<Loading label={t("settings.backups.restoring")} />{/if}
    <p class="actions">
      <Button disabled={restoring} onclick={closeRestore}>{t("common.cancel")}</Button>
      <Button variant="danger" disabled={restoring} onclick={restore}>
        {restoreError ? t("common.retry") : t("settings.backups.restoreConfirm")}
      </Button>
    </p>
  </Modal>
{/if}

<style>
  .empty,
  .message {
    margin: 0;
    color: var(--text-muted);
    line-height: 1.5;
  }
  .sets {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .set {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px 20px;
    padding: 13px 18px;
  }
  .set + .set {
    border-top: 1px solid var(--line);
  }
  .text {
    display: flex;
    flex: 1 1 240px;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .when {
    font-weight: 550;
    font-variant-numeric: tabular-nums;
  }
  .reason {
    color: var(--text);
    font-size: 13px;
  }
  .meta {
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
  .problem {
    color: var(--warning);
    font-size: 12.5px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .opt {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 12px 0 0;
    color: var(--text-muted);
    cursor: pointer;
  }
  .opt input {
    accent-color: var(--accent);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin: 16px 0 0;
  }
</style>
