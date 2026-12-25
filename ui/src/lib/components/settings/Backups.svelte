<script lang="ts">
  import { untrack } from "svelte";
  import { api, type BackupSetDto, type BackupsDto } from "../../api";
  import { lastBackupText, lockText, setLine, whenText } from "../../backups";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import { libraryErrorMessage } from "../../localLibrary";
  import type { MenuItem } from "../../menu.svelte";
  import { formatSize } from "../../settingsView";
  import type { Toasts } from "../../toasts.svelte";
  import Icon from "../Icon.svelte";
  import Loading from "../Loading.svelte";
  import BackupRow from "./BackupRow.svelte";
  import Button from "./Button.svelte";
  import DeleteBackupDialog from "./DeleteBackupDialog.svelte";
  import Notice from "./Notice.svelte";
  import RestoreDialog from "./RestoreDialog.svelte";
  import SettingsSection from "./SettingsSection.svelte";

  /// Settings → Storage → Backups (BK-D13 to BK-D17): when the last backup ran, then the sets,
  /// newest first, the five newest at first. While a problem with the playlists stands, the
  /// first row says so and restores from the newest set before it.
  let { toasts }: { toasts: Toasts } = $props();

  const SHOWN = 5;

  let data = $state.raw<BackupsDto | null>(null);
  let loadError = $state("");
  let older = $state(false);
  let keptShown = $state(false);
  let backingUp = $state(false);
  let restoring = $state.raw<{ set: BackupSetDto; list?: boolean; library?: boolean } | null>(null);
  let deleting = $state.raw<BackupSetDto | null>(null);
  let info = $state<HTMLElement | null>(null);

  const sets = $derived(data?.sets ?? []);
  const shown = $derived(older ? sets : sets.slice(0, SHOWN));
  const before = $derived(sets.find((set) => set.name === data?.problem?.restore_from) ?? null);
  const keptId = $props.id();

  async function load() {
    try {
      data = await api.libraryBackups();
      loadError = "";
    } catch (e) {
      loadError = libraryErrorMessage(errorMessage(e));
    }
  }
  $effect(() => {
    untrack(() => void load());
  });

  function failed(e: unknown) {
    toasts.show(libraryErrorMessage(errorMessage(e)), { severity: "error" });
  }

  async function backUpNow() {
    backingUp = true;
    try {
      await api.libraryBackupNow();
      toasts.show(t("backups.made"), { severity: "success" });
      await load();
    } catch (e) {
      failed(e);
    } finally {
      backingUp = false;
    }
  }

  function rowMenu(set: BackupSetDto): MenuItem[] {
    const lock = lockText(set);
    return [
      {
        id: "folder",
        label: t("backups.showFolder"),
        icon: "folder-open",
        run: () => void api.libraryBackupFolder(set.name).catch(failed),
      },
      {
        id: "delete",
        label: t("backups.delete"),
        icon: "trash-2",
        danger: true,
        divider: true,
        disabled: lock !== null,
        run: () => (deleting = set),
      },
      // Why not, on a line of its own: a disabled row is dimmed, its reason must be readable.
      ...(lock === null ? [] : [{ id: "why", label: lock, icon: "lock" as const, note: true, run: () => {} }]),
    ];
  }

  /// A plain press on the info button, Enter and tap all open its text; Escape and a press
  /// elsewhere close it.
  function onWindowKey(event: KeyboardEvent) {
    if (keptShown && event.key === "Escape") keptShown = false;
  }
  function onWindowPress(event: PointerEvent) {
    if (keptShown && event.target instanceof Node && !info?.contains(event.target)) keptShown = false;
  }
</script>

<svelte:window onkeydown={onWindowKey} onpointerdown={onWindowPress} />

{#snippet restoreButton(set: BackupSetDto)}
  {#if set.readable}
    <Button onclick={() => (restoring = { set })}>{t("backups.restore")}</Button>
  {:else if set.lock === null}
    <Button icon="trash-2" onclick={() => (deleting = set)}>{t("backups.delete")}</Button>
  {/if}
{/snippet}

<SettingsSection id="library-backups" title={t("backups.title")} description={t("backups.description")} icon="database">
  {#snippet actions()}
    <Button icon="folder-open" onclick={() => void api.libraryBackupFolder().catch(failed)}>{t("backups.openFolder")}</Button>
    <Button icon="save" disabled={backingUp || data === null} onclick={backUpNow}>{t("backups.now")}</Button>
  {/snippet}

  {#if loadError}
    <div class="pad"><Notice kind="warning">{loadError}</Notice></div>
  {/if}
  {#if data === null}
    {#if !loadError}<Loading />{/if}
  {:else}
    {#if data.problem !== null}
      <ul class="rows">
        <BackupRow
          icon="alert-triangle"
          tone="warn"
          title={data.problem.since === null
            ? t("backups.problem.unknown")
            : t("backups.problem.since", { when: whenText(data.problem.since) })}
          facts={before === null ? t("backups.problem.none") : t("backups.problem.kept")}
        >
          {#snippet action()}
            {#if before !== null}
              <Button
                variant="primary"
                icon="rotate-ccw"
                onclick={() => (restoring = { set: before, list: true, library: true })}
              >
                {t("backups.problem.restore", { when: whenText(before.created_at) })}
              </Button>
            {/if}
          {/snippet}
        </BackupRow>
      </ul>
    {:else if sets.length > 0}
      <ul class="rows">
        <BackupRow
          icon="check"
          tone="ok"
          title={lastBackupText(sets[0].created_at)}
          facts={t("backups.count", { count: sets.length, size: formatSize(sets.reduce((sum, set) => sum + set.bytes, 0)) })}
        >
          {#snippet action()}
            <span class="info" bind:this={info}>
              <button
                aria-expanded={keptShown}
                aria-controls={keptId}
                aria-label={t("backups.keptLabel")}
                title={t("backups.keptLabel")}
                onclick={() => (keptShown = !keptShown)}
              >
                <Icon name="info" size={15} />
              </button>
              <!-- Always there, so its text is announced when it appears. -->
              <span class="kept" class:shown={keptShown} id={keptId} role="status">
                {#if keptShown && data}
                  {t("backups.kept", { daily: data.kept_daily, change: data.kept_before_change })}
                {/if}
              </span>
            </span>
          {/snippet}
        </BackupRow>
      </ul>
    {/if}
    {#if sets.length === 0}
      <p class="empty">{t("backups.empty")}</p>
    {:else}
      <ul class="rows">
        {#each shown as set (set.name)}
          {@const line = setLine(set, data.app_version)}
          <BackupRow
            icon={line.icon}
            tone={line.special ? "special" : "plain"}
            title={line.title}
            facts={set.readable ? line.facts : ""}
            flag={set.readable
              ? set.after_problem
                ? t("backups.afterProblem")
                : ""
              : t("backups.unreadable", { problem: set.problem ?? t("backups.unknownProblem") })}
            lock={lockText(set)}
            more={{ label: t("backups.more"), items: () => rowMenu(set) }}
          >
            {#snippet action()}{@render restoreButton(set)}{/snippet}
          </BackupRow>
        {/each}
      </ul>
      {#if sets.length > SHOWN}
        <button class="older" aria-expanded={older} onclick={() => (older = !older)}>
          <Icon name={older ? "chevron-up" : "chevron-down"} size={14} />
          {older ? t("backups.fewer") : t("backups.older", { count: sets.length - SHOWN })}
        </button>
      {/if}
    {/if}
  {/if}
</SettingsSection>

{#if restoring !== null}
  {#key restoring}
    <RestoreDialog
      origin={{ kind: "set", name: restoring.set.name }}
      createdAt={restoring.set.created_at}
      list={restoring.list}
      library={restoring.library}
      {toasts}
      onclose={() => (restoring = null)}
      ondone={() => void load()}
    />
  {/key}
{/if}
{#if deleting !== null}
  <DeleteBackupDialog
    set={deleting}
    onclose={() => (deleting = null)}
    ondeleted={() => {
      deleting = null;
      toasts.show(t("backups.deleted"), { severity: "success" });
      void load();
    }}
    onbringback={() => {
      if (deleting !== null) restoring = { set: deleting, library: true };
      deleting = null;
    }}
  />
{/if}

<style>
  .pad {
    padding: 14px 18px 0;
  }
  .empty {
    margin: 0;
    padding: 14px 18px;
    color: var(--text-muted);
    line-height: 1.5;
  }
  .rows {
    margin: 0;
    padding: 4px 0;
    list-style: none;
  }
  .rows + .rows {
    border-top: 1px solid var(--line);
  }
  .older {
    display: flex;
    align-items: center;
    align-self: flex-start;
    gap: 6px;
    margin: 0 0 8px;
    /* Under the rows' text: their padding, icon and gap. */
    padding: 6px 18px 6px 62px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
  }
  .older:hover {
    color: var(--text);
  }
  .info {
    position: relative;
    display: grid;
  }
  .info button {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .info button:hover,
  .info button[aria-expanded="true"] {
    background: var(--surface-3);
    color: var(--text);
  }
  .kept {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 5;
    width: max-content;
    max-width: min(300px, 70vw);
  }
  .kept.shown {
    padding: 9px 11px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-float);
    backdrop-filter: blur(var(--glass-blur));
    box-shadow: 0 12px 32px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.45;
  }
</style>
