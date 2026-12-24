<script lang="ts">
  import { untrack } from "svelte";
  import { api, type BackupDeletePlan, type BackupSetDto } from "../../api";
  import { dayText, nameList, sentence, whenText } from "../../backups";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import { libraryErrorMessage } from "../../localLibrary";
  import DialogFooter from "../DialogFooter.svelte";
  import Icon from "../Icon.svelte";
  import Modal from "../Modal.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";

  /// Confirms deleting a backup (BK-D16): what goes, what does not change, and where its
  /// playlists still are. When the set is the last copy of one, it says so and offers to bring
  /// it back first. *Delete* waits for that answer.
  let {
    set: given,
    onclose,
    ondeleted,
    onbringback,
  }: {
    set: BackupSetDto;
    onclose: () => void;
    ondeleted: () => void;
    /// Opens the restore dialog on what would be lost.
    onbringback: () => void;
  } = $props();

  /// Its caller lets go of the set as the dialog closes, so it is read once.
  const set = untrack(() => given);

  let plan = $state.raw<BackupDeletePlan | null>(null);
  let busy = $state(false);
  let error = $state("");

  $effect(() => {
    untrack(() => {
      api.libraryBackupDeletePlan(set.name).then(
        (answer) => (plan = answer),
        (e: unknown) => (error = libraryErrorMessage(errorMessage(e))),
      );
    });
  });

  const when = whenText(set.created_at);
  const lost = $derived(plan?.last_copies ?? []);
  const where = $derived.by(() => {
    if (plan === null || lost.length > 0) return "";
    const about = plan.subject;
    if (about === null) return plan.playlists > 0 ? t("backups.remove.elsewhere") : "";
    if (about.here) return t("backups.remove.here", { name: about.name });
    const others = about.other_backups;
    if (about.until === null) return others > 0 ? t("backups.remove.inOthers", { name: about.name, count: others }) : "";
    const day = dayText(about.until);
    return others > 0
      ? t("backups.remove.inBoth", { name: about.name, day, count: others })
      : t("backups.remove.inDeleted", { name: about.name, day });
  });

  async function remove() {
    busy = true;
    error = "";
    try {
      await api.libraryBackupDelete(set.name);
      ondeleted();
    } catch (e) {
      error = libraryErrorMessage(errorMessage(e));
      busy = false;
    }
  }
</script>

<Modal title={t("backups.remove.title")} form width={500} onclose={() => !busy && onclose()}>
  <p>
    {set.subject
      ? t("backups.remove.textBefore", { when, name: set.subject.name })
      : t("backups.remove.text", { when })}
  </p>
  {#if lost.length > 0}
    <p class="say warn">
      <Icon name="alert-triangle" size={14} />
      <span>{t("backups.remove.last", { names: nameList(lost.map((playlist) => playlist.name)), count: lost.length })}</span>
    </p>
  {:else if where !== ""}
    <p class="say"><Icon name="check" size={14} /><span>{sentence(where)}</span></p>
  {/if}
  {#if error}<Notice kind="warning">{error}</Notice>{/if}
  <DialogFooter>
    {#if lost.length > 0}
      <Button icon="rotate-ccw" disabled={busy} onclick={onbringback}>
        {lost.length === 1 ? t("backups.remove.bringBack", { name: lost[0].name }) : t("backups.remove.bringBackMany")}
      </Button>
    {/if}
    <Button disabled={busy} onclick={onclose}>{t("common.cancel")}</Button>
    <Button variant="danger" icon="trash-2" disabled={busy || plan === null} onclick={remove}>{t("menu.delete")}</Button>
  </DialogFooter>
</Modal>

<style>
  p {
    margin: 0 0 8px;
    color: var(--text-muted);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .say {
    display: flex;
    gap: 9px;
    margin-top: 4px;
    color: var(--text);
    font-size: 13px;
  }
  .say :global(svg) {
    flex: none;
    margin-top: 3px;
    color: var(--success);
  }
  .say.warn :global(svg) {
    color: var(--warning);
  }
</style>
