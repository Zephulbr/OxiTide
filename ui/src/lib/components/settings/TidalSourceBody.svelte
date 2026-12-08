<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Config, type Quality } from "../../api";
  import { t } from "../../i18n.svelte";
  import type { OwnProfile } from "../../ownProfile";
  import { load as loadCached, peek } from "../../viewCache";
  import { myProfileSource } from "../../viewData";
  import type { SourceEntry } from "../../sources.svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import TidalSignInForm from "../TidalSignInForm.svelte";
  import Button from "./Button.svelte";
  import Select from "./Select.svelte";
  import SettingRow from "./SettingRow.svelte";
  import ToggleRow from "./ToggleRow.svelte";

  /// TIDAL's rows on its Sources card (V2-D38): the account, the streaming quality and
  /// allow-fallback. They moved here from System and Playback; their ids keep the old search
  /// entries pointing at them. The account follows the session (`tidalSignedIn`, the window's
  /// gate): a source can be off with a session still held, so the state alone cannot say it.
  let {
    entry,
    tidalSignedIn,
    config,
    onConfig,
    onError,
    onLogout,
    onSignedIn,
  }: {
    entry: SourceEntry;
    /// TIDAL holds a session (the gate's answer, not the source's state).
    tidalSignedIn: boolean;
    config: Config;
    onConfig: (next: Config) => void;
    onError: (failure: unknown) => void;
    onLogout: () => void;
    onSignedIn: () => void;
  } = $props();

  let confirmingLogout = $state(false);

  /// The signed-in profile's name for the Account row, from the page cache the Profiles page
  /// shares; none until it loads, or when the account has no profile.
  const meSource = myProfileSource();
  let me = $state<OwnProfile | null>(peek(meSource) ?? null);
  const accountName = $derived(me?.profile?.name || me?.profile?.handle || me?.artist?.name || null);

  $effect(() => {
    if (!tidalSignedIn) return;
    untrack(() => {
      loadCached(meSource, (value) => (me = value)).catch(() => {
        // No name: the row keeps its plain description.
      });
    });
  });

  /// Switched on (any state but `disabled`). A switched-off TIDAL offers no sign-in: turning it
  /// on comes first.
  const on = $derived(entry.state !== "disabled");

  const QUALITY_OPTIONS: { value: Quality; label: string; hint: string }[] = [
    { value: "low", label: "Low", hint: "HE-AAC 96 kbps" },
    { value: "high", label: "High", hint: "AAC 320 kbps" },
    { value: "lossless", get label() { return t("settings.opt.quality.lossless"); }, get hint() { return t("settings.opt.quality.losslessHint"); } },
    { value: "max", get label() { return t("settings.opt.quality.max"); }, get hint() { return t("settings.opt.quality.maxHint"); } },
  ];

  function setQuality(quality: Quality) {
    onConfig({ ...config, streaming: { ...config.streaming, quality } });
    api.setPreferredQuality(quality).catch(onError);
  }

  function setAllowFallback(enabled: boolean) {
    onConfig({ ...config, streaming: { ...config.streaming, allow_fallback: enabled } });
    api.setAllowFallback(enabled).catch(onError);
  }
</script>

<SettingRow
  id="logout"
  label={t("sources.tidal.account")}
  description={tidalSignedIn
    ? accountName
      ? t("sources.tidal.signedInAs", { name: accountName })
      : t("settings.logout.description")
    : on
      ? t("sources.tidal.signedOut")
      : t("sources.tidal.turnOnToSignIn")}
>
  {#if tidalSignedIn}
    <Button variant="danger" icon="log-out" onclick={() => (confirmingLogout = true)}>{t("settings.logout.label")}</Button>
  {/if}
</SettingRow>
{#if !tidalSignedIn && on}
  <SettingRow id="tidal-sign-in" label={t("sources.tidal.signIn")} stacked>
    <TidalSignInForm onLogin={onSignedIn} />
  </SettingRow>
{/if}
<SettingRow id="quality" label={t("settings.quality.label")} description={t("settings.quality.description")}>
  <Select
    label={t("settings.quality.label")}
    value={config.streaming.quality}
    options={QUALITY_OPTIONS}
    onchange={setQuality}
  />
</SettingRow>
<ToggleRow
  id="allow-fallback"
  label={t("settings.allowFallback.label")}
  description={t("settings.allowFallback.description")}
  checked={config.streaming.allow_fallback}
  onchange={setAllowFallback}
/>

{#if confirmingLogout}
  <ConfirmDialog
    title={t("settings.logout.title")}
    message={t("settings.logout.message")}
    confirmLabel={t("settings.logout.label")}
    onconfirm={() => {
      confirmingLogout = false;
      onLogout();
    }}
    oncancel={() => (confirmingLogout = false)}
  />
{/if}
