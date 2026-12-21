<script lang="ts">
  import { untrack } from "svelte";
  import { api, type ConnectOnQuit, type ConnectSettingsDto, type KnownCastDeviceDto } from "../../api";
  import { cast, CONNECT_DEFAULTS } from "../../cast.svelte";
  import { copyText } from "../../clipboard";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import type { Toasts } from "../../toasts.svelte";
  import Icon from "../Icon.svelte";
  import Button from "./Button.svelte";
  import Segmented from "./Segmented.svelte";
  import SettingRow from "./SettingRow.svelte";
  import SettingsSection from "./SettingsSection.svelte";
  import ToggleRow from "./ToggleRow.svelte";

  /// Settings → Connections → TIDAL Connect (TC-D3, TC-D8, TC-D9; spec §5.8, §8). Every
  /// change writes the whole `[connect]` object (`set_connect_settings`), optimistically,
  /// and puts the previous value back if the write fails. Until the first read answers,
  /// the controls show the defaults, disabled. The settings and the known devices live in
  /// the cast store, which the output menus' Connect section reads too.
  let { toasts }: { toasts: Pick<Toasts, "show"> } = $props();

  let copying = $state(false);

  const settings = $derived(cast.settings);
  const known = $derived(cast.known);
  const shown = $derived(settings ?? CONNECT_DEFAULTS);

  function fail(e: unknown) {
    toasts.show(errorMessage(e), { severity: "error" });
  }

  $effect(() => {
    untrack(() => {
      cast.loadSettings().catch(fail);
      cast.loadKnown().catch(fail);
    });
  });

  async function save(patch: Partial<ConnectSettingsDto>) {
    if (settings === null) return;
    await cast.saveSettings(patch).catch(fail);
  }

  /// No confirm: forgetting is harmless, the next cast from this PC adds it back.
  async function forget(device: KnownCastDeviceDto) {
    await cast.forget(device.id).catch(fail);
  }

  async function copyReport() {
    copying = true;
    try {
      const copied = await copyText(await api.getCastReport());
      toasts.show(copied ? t("settings.connectReport.copied") : t("settings.connectReport.copyFailed"), {
        severity: copied ? "success" : "error",
      });
    } catch (e) {
      fail(e);
    } finally {
      copying = false;
    }
  }

  const onQuitOptions = $derived<{ value: ConnectOnQuit; label: string; hint?: string }[]>([
    { value: "ask", label: t("settings.connectOnQuit.ask") },
    { value: "stop", label: t("settings.connectOnQuit.stop") },
    { value: "leave", label: t("settings.connectOnQuit.leave"), hint: t("settings.connectOnQuit.leaveHelp") },
  ]);
</script>

<SettingsSection
  title={t("settings.section.tidalConnect")}
  description={t("settings.section.tidalConnect.description")}
  icon="cast"
>
  <ToggleRow
    id="connect-devices"
    label={t("settings.connectDevices.label")}
    description={t("settings.connectDevices.description")}
    checked={shown.show_devices}
    disabled={settings === null}
    onchange={(show_devices) => save({ show_devices })}
  />

  <SettingRow
    id="connect-on-quit"
    label={t("settings.connectOnQuit.label")}
    description={shown.on_quit === "leave" ? t("settings.connectOnQuit.leaveHelp") : t("settings.connectOnQuit.description")}
    disabled={settings === null}
  >
    <Segmented
      label={t("settings.connectOnQuit.label")}
      value={shown.on_quit}
      options={onQuitOptions}
      disabled={settings === null}
      onchange={(on_quit) => save({ on_quit })}
    />
  </SettingRow>

  <SettingRow
    id="connect-known"
    label={t("settings.connectKnown.label")}
    description={known && known.length > 0 ? t("settings.connectKnown.description") : undefined}
    stacked
  >
    {#if known !== null && known.length === 0}
      <p class="empty">{t("settings.connectKnown.empty")}</p>
    {:else if known !== null}
      <ul class="devices">
        {#each known as device (device.id)}
          <li>
            <span class="icon"><Icon name="speaker" size={16} /></span>
            <span class="name">{device.name}</span>
            <Button
              aria-label={t("settings.connectKnown.forgetNamed", { name: device.name })}
              onclick={() => forget(device)}
            >
              {t("settings.connectKnown.forget")}
            </Button>
          </li>
        {/each}
      </ul>
    {/if}
  </SettingRow>

  <ToggleRow
    id="connect-log"
    label={t("settings.connectLog.label")}
    description={t("settings.connectLog.description")}
    checked={shown.cast_log}
    disabled={settings === null}
    onchange={(cast_log) => save({ cast_log })}
  />

  <SettingRow
    id="connect-report"
    label={t("settings.connectReport.label")}
    description={t("settings.connectReport.description")}
  >
    <Button icon="copy" disabled={copying} onclick={copyReport}>{t("settings.connectReport.copy")}</Button>
  </SettingRow>

  <p class="foot">{t("settings.connect.explainer")}</p>
</SettingsSection>

<style>
  .empty {
    margin: 0;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  /* The phone remote's paired-phones list, name only. */
  .devices {
    margin: 0;
    padding: 0;
    list-style: none;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  .devices li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
  }
  .devices li + li {
    border-top: 1px solid var(--line);
  }
  .icon {
    display: inline-grid;
    flex: none;
    color: var(--text-muted);
  }
  .name {
    flex: 1 1 auto;
    min-width: 0;
    overflow-wrap: anywhere;
    font-weight: 600;
  }
  .foot {
    margin: 0;
    padding: 12px 18px 14px;
    border-top: 1px solid var(--line);
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.5;
  }
</style>
