<script lang="ts">
  import { api, type HotkeyStatus } from "../../api";
  import { copyText } from "../../clipboard";
  import { HOTKEY_ACTIONS } from "../../hotkeys";
  import { t } from "../../i18n.svelte";
  import type { Toasts } from "../../toasts.svelte";
  import Button from "./Button.svelte";
  import SettingRow from "./SettingRow.svelte";

  /// The global hotkeys where OxiTide cannot register keys itself: a Wayland session on
  /// Linux (spec LX-D7). The desktop's portal holds the keys, or, without one, a shortcut
  /// set in the desktop runs a command. The commands also show while the desktop has not
  /// answered, because some never do.
  let { status, toasts }: { status: HotkeyStatus; toasts: Toasts } = $props();

  const commands = $derived(status.way === "commands" || status.phase === "waiting");
  const help = $derived.by(() => {
    if (status.way === "commands") return t("settings.hotkeys.noneHelp");
    if (status.phase === "waiting") return t("settings.hotkeys.waiting");
    if (status.phase === "idle") return t("settings.hotkeys.idle");
    return status.can_change ? t("settings.hotkeys.ready") : t("settings.hotkeys.readyElsewhere");
  });

  async function copy(command: string) {
    if (await copyText(command)) toasts.show(t("remoteSettings.copied"), { severity: "success" });
  }

  function change() {
    api.changePortalHotkeys().catch((e) => toasts.show(String(e), { severity: "error" }));
  }
</script>

<SettingRow
  id="hotkeys-desktop"
  label={status.way === "commands" ? t("settings.hotkeys.none") : t("settings.hotkeys.byDesktop")}
  description={help}
>
  {#if status.way === "portal" && status.phase === "idle"}
    <Button onclick={() => void api.setUpPortalHotkeys()}>{t("settings.hotkeys.setUp")}</Button>
  {:else if status.can_change}
    <Button onclick={change}>{t("settings.hotkeys.change")}</Button>
  {/if}
</SettingRow>
{#each HOTKEY_ACTIONS as entry (entry.id)}
  {@const command = status.commands[entry.id]}
  <SettingRow id={`hotkey-${entry.id}`} label={entry.label}>
    {#if commands && command}
      <code>{command}</code>
      <Button aria-label={t("settings.hotkeys.copyCommand", { action: entry.label })} onclick={() => void copy(command)}>
        {t("remoteSettings.copy")}
      </Button>
    {:else}
      <kbd class:unset={!status.keys[entry.id]}>{status.keys[entry.id] || t("settings.hotkeyUnset")}</kbd>
    {/if}
  </SettingRow>
{/each}

<style>
  kbd {
    display: inline-block;
    min-width: 14ch;
    padding: 4px 10px;
    border: 1px solid var(--line);
    border-bottom-width: 2px;
    border-radius: 6px;
    background: var(--surface-2);
    color: var(--text);
    font: 600 12.5px/1.3 var(--font-ui);
    text-align: center;
  }
  kbd.unset {
    color: var(--text-muted);
    font-weight: 500;
  }
  code {
    overflow-wrap: anywhere;
    color: var(--text-muted);
    font-size: 12.5px;
    user-select: text;
  }
</style>
