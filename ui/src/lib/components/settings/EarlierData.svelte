<script lang="ts">
  import { untrack } from "svelte";
  import { api, type EarlierDataDto } from "../../api";
  import { dayText, earlierLine } from "../../backups";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import type { MenuItem } from "../../menu.svelte";
  import { formatSize } from "../../settingsView";
  import type { Toasts } from "../../toasts.svelte";
  import DialogFooter from "../DialogFooter.svelte";
  import Modal from "../Modal.svelte";
  import BackupRow from "./BackupRow.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";
  import RestoreDialog from "./RestoreDialog.svelte";
  import SettingsSection from "./SettingsSection.svelte";

  /// Earlier OxiTide data (BK-D14): the copy of the 1.x data the move to 2.0 made, and after a
  /// round trip the 2.0 data 1.x set aside. There is no card while there is neither.
  let { toasts }: { toasts: Toasts } = $props();

  let list = $state.raw<EarlierDataDto[]>([]);
  let bringing = $state.raw<EarlierDataDto | null>(null);
  let deleting = $state.raw<EarlierDataDto | null>(null);
  let sure = $state(false);
  let busy = $state(false);
  let error = $state("");

  const copies = $derived(list.filter((data) => data.kind === "v1_copy").length);

  async function load() {
    try {
      list = await api.earlierData();
    } catch {
      // Nothing is known about earlier data: no card.
    }
  }
  $effect(() => {
    untrack(() => void load());
  });

  function failed(e: unknown) {
    toasts.show(errorMessage(e), { severity: "error" });
  }

  function rowMenu(data: EarlierDataDto): MenuItem[] {
    return [
      {
        id: "folder",
        label: t("backups.showFolder"),
        icon: "folder-open",
        run: () => void api.earlierDataFolder(data.name).catch(failed),
      },
      {
        id: "delete",
        label: t("backups.delete"),
        icon: "trash-2",
        danger: true,
        divider: true,
        run: () => {
          sure = false;
          error = "";
          deleting = data;
        },
      },
    ];
  }

  async function remove(data: EarlierDataDto) {
    busy = true;
    error = "";
    try {
      await api.earlierDataDelete(data.name);
      deleting = null;
      toasts.show(t("earlier.deleted"), { severity: "success" });
      await load();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

{#if list.length > 0}
  <SettingsSection id="earlier-data" title={t("earlier.title")} description={t("earlier.description")} icon="archive">
    <ul class="rows">
      {#each list as data (data.name)}
        {@const line = earlierLine(data)}
        <BackupRow
          icon="archive"
          title={line.title}
          facts={line.facts}
          more={{ label: t("earlier.more"), items: () => rowMenu(data) }}
        >
          {#snippet action()}
            {#if data.kind === "v1_copy"}
              <Button onclick={() => (bringing = data)}>{t("earlier.bringIn")}</Button>
            {/if}
          {/snippet}
        </BackupRow>
      {/each}
    </ul>
  </SettingsSection>
{/if}

{#if bringing !== null}
  <RestoreDialog
    origin={{ kind: "earlier", name: bringing.name }}
    createdAt={bringing.at}
    {toasts}
    onclose={() => (bringing = null)}
    ondone={() => {}}
  />
{/if}

{#if deleting !== null}
  {@const data = deleting}
  {@const old = data.kind === "v1_copy"}
  {@const facts = { day: dayText(data.at), size: formatSize(data.bytes) }}
  <Modal
    title={old ? t("earlier.v1Delete.title") : t("earlier.v2Delete.title")}
    form
    width={500}
    onclose={() => !busy && (deleting = null)}
  >
    {#if old}
      <p>{t("earlier.v1Delete.what", facts)}</p>
      <p>{copies > 1 ? t("earlier.v1Delete.another") : t("earlier.v1Delete.after")}</p>
      <label class="sure">
        <input type="checkbox" bind:checked={sure} disabled={busy} />
        {t("earlier.v1Delete.sure")}
      </label>
    {:else}
      <p>{t("earlier.v2Delete.what", facts)}</p>
    {/if}
    {#if error}<Notice kind="warning">{error}</Notice>{/if}
    <DialogFooter>
      <Button disabled={busy} onclick={() => (deleting = null)}>{t("common.cancel")}</Button>
      <Button variant="danger" icon="trash-2" disabled={busy || (old && !sure)} onclick={() => void remove(data)}>
        {t("menu.delete")}
      </Button>
    </DialogFooter>
  </Modal>
{/if}

<style>
  .rows {
    margin: 0;
    padding: 4px 0;
    list-style: none;
  }
  p {
    margin: 0 0 8px;
    color: var(--text-muted);
    line-height: 1.5;
  }
  .sure {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 4px 0 0;
    cursor: pointer;
  }
  .sure input {
    accent-color: var(--accent);
  }
</style>
