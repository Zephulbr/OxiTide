<script lang="ts">
  import type { Snippet } from "svelte";
  import { sources, type SourceEntry } from "../../sources.svelte";
  import { t } from "../../i18n.svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import Icon from "../Icon.svelte";
  import SourceStateChip from "../SourceStateChip.svelte";
  import Button from "./Button.svelte";
  import SettingRow from "./SettingRow.svelte";
  import SettingsSection from "./SettingsSection.svelte";
  import ToggleRow from "./ToggleRow.svelte";

  /// One source's card on Settings → Sources (V2-D38): its state chip and activity, the
  /// on/off switch, *Default at startup*, the ↑/↓ order buttons and *Remove…* (two steps,
  /// the second saying it is final, when the favorites go too). The source's own rows come
  /// in through `body`. The card only shows and asks; the panel makes the change.
  let {
    entry,
    isDefault,
    turnOffAllowed,
    canMoveUp,
    canMoveDown,
    body,
    onToggle,
    onDefault,
    onMove,
    onRemove,
  }: {
    entry: SourceEntry;
    isDefault: boolean;
    /// False for the last source that is on: its switch is locked, with the reason.
    turnOffAllowed: boolean;
    canMoveUp: boolean;
    canMoveDown: boolean;
    body: Snippet;
    onToggle: (on: boolean) => void;
    onDefault: () => void;
    onMove: (delta: -1 | 1) => void;
    /// Removes the source; `alsoDeleteData` takes its favorites and playlist entries too.
    onRemove: (alsoDeleteData: boolean) => void;
  } = $props();

  /// The remove dialogs: the first asks (its checkbox is *Also delete…*), the second is final.
  let dialog = $state<"remove" | "final" | null>(null);

  const off = $derived(entry.state === "disabled");
  const lockedOn = $derived(!off && !turnOffAllowed);
  const title = $derived(entry.kind === "local" ? t("source.local") : entry.name);
  const description = $derived(
    entry.kind === "local" ? t("sources.local.description") : t("sources.tidal.description"),
  );
  const removeHelp = $derived(
    entry.kind === "local" ? t("sources.remove.localHelp") : t("sources.remove.tidalHelp"),
  );
</script>

<SettingsSection title={title} description={description} icon={entry.kind === "local" ? "hard-drive" : "radio"}>
  {#snippet actions()}
    <SourceStateChip state={entry.state} message={entry.message} activity={sources.activity(entry.key)} />
  {/snippet}

  <ToggleRow
    label={t("sources.enabled.label")}
    description={lockedOn ? t("sources.enabled.lastOn") : t("sources.enabled.description")}
    checked={!off}
    disabled={lockedOn}
    onchange={onToggle}
  />
  <SettingRow
    label={t("sources.default.label")}
    description={off ? t("sources.default.offHelp") : t("sources.default.description")}
    disabled={off}
  >
    {#if isDefault}
      <span class="current">{t("sources.default.current")}</span>
    {:else}
      <Button disabled={off} onclick={onDefault}>{t("sources.default.make")}</Button>
    {/if}
  </SettingRow>
  <SettingRow label={t("sources.order.label")} description={t("sources.order.description")}>
    <div class="arrows">
      <button
        type="button"
        class="tool-btn compact arrow"
        data-move={`${entry.key}:up`}
        aria-disabled={!canMoveUp}
        aria-label={t("sources.order.up", { name: title })}
        title={t("sources.order.up", { name: title })}
        onclick={() => canMoveUp && onMove(-1)}
      >
        <Icon name="arrow-up" size={15} />
      </button>
      <button
        type="button"
        class="tool-btn compact arrow"
        data-move={`${entry.key}:down`}
        aria-disabled={!canMoveDown}
        aria-label={t("sources.order.down", { name: title })}
        title={t("sources.order.down", { name: title })}
        onclick={() => canMoveDown && onMove(1)}
      >
        <Icon name="arrow-down" size={15} />
      </button>
    </div>
  </SettingRow>

  {@render body()}

  <SettingRow
    label={t("sources.remove.label")}
    description={lockedOn ? t("sources.enabled.lastOn") : removeHelp}
    disabled={lockedOn}
  >
    <Button variant="danger" icon="trash-2" disabled={lockedOn} onclick={() => (dialog = "remove")}>
      {t("sources.remove.button")}
    </Button>
  </SettingRow>
</SettingsSection>

{#if dialog === "remove"}
  <ConfirmDialog
    title={t("sources.remove.title", { name: title })}
    message={removeHelp}
    confirmLabel={t("sources.remove.action")}
    optOutLabel={t("sources.remove.alsoData")}
    onconfirm={(alsoDeleteData) => {
      if (alsoDeleteData) {
        dialog = "final";
      } else {
        dialog = null;
        onRemove(false);
      }
    }}
    oncancel={() => (dialog = null)}
  />
{:else if dialog === "final"}
  <ConfirmDialog
    title={t("sources.remove.finalTitle")}
    message={t("sources.remove.final", { name: title })}
    confirmLabel={t("sources.remove.finalAction")}
    onconfirm={() => {
      dialog = null;
      onRemove(true);
    }}
    oncancel={() => (dialog = null)}
  />
{/if}

<style>
  .current {
    color: var(--text-muted);
    font-weight: 600;
  }
  .arrows {
    display: flex;
    gap: 6px;
  }
  /* aria-disabled, not disabled: a disabled button drops focus, and the arrow at the end of
     the list is where the focus sits after a move. */
  .arrow[aria-disabled="true"] {
    opacity: 0.4;
    cursor: default;
  }
  .arrow :global(svg) {
    display: block;
  }
</style>
