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
  import Toggle from "./Toggle.svelte";

  /// One source's card on Settings → Sources (V2-D38). The header strip holds what every
  /// source has: its state chip and activity, *Default* (a badge, or *Make default* for a
  /// source that is on), the ↑/↓ order buttons and the on/off switch. The source's own rows
  /// come in through `body`; *Remove…* (two steps, the second saying it is final, when the
  /// favorites go too) closes the card for every source but TIDAL, whose switch and Log out
  /// cover it (UP-D6). The card only shows and asks; the panel makes the change.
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
  const removable = $derived(entry.kind !== "tidal");
  const removeHelp = $derived(t("sources.remove.localHelp"));
</script>

<SettingsSection title={title} description={description} icon={entry.kind === "local" ? "hard-drive" : "radio"}>
  {#snippet actions()}
    <div class="strip">
      <SourceStateChip state={entry.state} message={entry.message} activity={sources.activity(entry.key)} />
      {#if isDefault}
        <span class="default" title={t("sources.default.description")}>{t("sources.default.current")}</span>
      {:else if !off}
        <Button title={t("sources.default.description")} onclick={onDefault}>{t("sources.default.make")}</Button>
      {/if}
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
      <Toggle checked={!off} label={t("sources.enabled.toggle", { name: title })} disabled={lockedOn} onchange={onToggle} />
    </div>
  {/snippet}

  <!-- What the switch means, where it matters: why it is locked, or what off kept. -->
  {#if lockedOn}
    <p class="note set-row">{t("sources.enabled.lastOn")}</p>
  {:else if off}
    <p class="note set-row">{t("sources.enabled.description")}</p>
  {/if}

  {@render body()}

  {#if removable}
    <SettingRow
      label={t("sources.remove.label")}
      description={lockedOn ? t("sources.enabled.lastOn") : removeHelp}
      disabled={lockedOn}
    >
      <Button variant="danger" icon="trash-2" disabled={lockedOn} onclick={() => (dialog = "remove")}>
        {t("sources.remove.button")}
      </Button>
    </SettingRow>
  {/if}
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
  /* The header strip: state, default, order and the switch, in one line that wraps under
     the title when the card is narrow (SettingsSection's header wraps). */
  .strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 10px;
  }
  .default {
    padding: 3px 10px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
    font-size: 12px;
    font-weight: 600;
  }
  .arrows {
    display: flex;
    gap: 4px;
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
  /* A row of the card (the hairlines between rows count it), text only. */
  .note {
    margin: 0;
    padding: 11px 18px;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
</style>
