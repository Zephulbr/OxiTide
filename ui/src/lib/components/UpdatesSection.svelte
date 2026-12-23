<script lang="ts">
  // Settings → System → Updates (update flow spec UF-D15): the version with one
  // status line and one action, every release's notes, and the startup check.
  // The update itself is handled in the sheet (`UpdateSheet.svelte`) through
  // the shared store, so the badge, the sheet and this card always agree.
  import { api, type UpdateSupport } from "../api";
  import { errorMessage } from "../errors";
  import { t } from "../i18n.svelte";
  import { majorOf } from "../releaseNotes";
  import { updates as shared, type Updates } from "../updates.svelte";
  import { WELCOME_MAJOR } from "../welcome/features";
  import Button from "./settings/Button.svelte";
  import Notice from "./settings/Notice.svelte";
  import SettingRow from "./settings/SettingRow.svelte";
  import SettingsSection from "./settings/SettingsSection.svelte";
  import ToggleRow from "./settings/ToggleRow.svelte";

  let { updates = shared }: { updates?: Updates } = $props();

  let support = $state<UpdateSupport | null>(null);
  let toggleError = $state("");

  $effect(() => {
    api
      .getUpdateSupport()
      .then((value) => (support = value))
      .catch((e) => (toggleError = errorMessage(e)));
  });

  async function setCheckOnStart(enabled: boolean) {
    if (!support) return;
    const previous = support.check_on_start;
    support = { ...support, check_on_start: enabled };
    toggleError = "";
    try {
      await api.setUpdateCheckOnStart(enabled);
    } catch (e) {
      support = { ...support, check_on_start: previous };
      toggleError = errorMessage(e);
    }
  }

  const version = $derived(updates.info?.version ?? "");

  /// The status line under the version.
  const status = $derived.by(() => {
    if (!support) return "";
    if (!support.supported) return support.reason ?? "";
    switch (updates.phase) {
      case "checking":
        return t("updates.checking");
      case "current":
        return t("updates.current");
      case "available":
        return updates.info?.skipped
          ? t("updates.statusSkipped", { version })
          : t("updates.available", { version });
      case "downloading":
        return t("updates.statusDownloading", { version, fraction: updates.fraction ?? 0 });
      case "ready":
      case "installing":
        return t("updates.readyToast", { version });
      case "scheduled":
        return t("updates.scheduledToast");
      default:
        return "";
    }
  });

  const error = $derived(toggleError || (updates.sheet === "review" ? "" : updates.error));
</script>

<SettingsSection title={t("settings.section.updates")} icon="download">
  {#if support}
    <SettingRow
      id="updates-check"
      label={t("updates.sheetTitle", { version: support.current_version })}
      description={status}
    >
      {#if support.supported}
        {#if updates.phase === "available"}
          <Button
            variant={updates.info?.skipped ? "secondary" : "primary"}
            icon="circle-arrow-up"
            onclick={() => updates.openReview()}
          >{t("updates.review")}</Button>
        {:else if updates.phase === "downloading"}
          <Button onclick={() => updates.openReview()}>{t("updates.show")}</Button>
        {:else if updates.phase === "ready" || updates.phase === "installing"}
          <Button variant="primary" icon="rotate-cw" onclick={() => updates.openReview()}>
            {t("updates.restartToUpdate")}
          </Button>
        {:else if updates.phase === "scheduled"}
          <Button icon="clock" onclick={() => updates.disarm()}>{t("updates.dontRestart")}</Button>
        {:else}
          <Button
            icon="refresh-cw"
            disabled={updates.phase === "checking"}
            onclick={() => void updates.check()}
          >{t("settings.updatesCheck.label")}</Button>
        {/if}
      {/if}
    </SettingRow>
    <SettingRow
      id="release-notes"
      label={t("updates.releaseNotes")}
      description={t("settings.releaseNotes.help")}
    >
      <Button icon="scroll-text" onclick={() => updates.openHistory()}>{t("updates.releaseNotes")}</Button>
    </SettingRow>
    {#if majorOf(support.current_version) === WELCOME_MAJOR}
      <SettingRow id="welcome" label={t("settings.welcome.label")} description={t("settings.welcome.help")}>
        <Button icon="sparkles" onclick={() => updates.openWelcome()}>{t("updates.show")}</Button>
      </SettingRow>
    {/if}
    {#if support.supported}
      <ToggleRow
        id="updates-start"
        label={t("settings.updatesStart.label")}
        checked={support.check_on_start}
        onchange={setCheckOnStart}
      />
    {/if}
  {/if}
  {#if error}
    <div class="inset"><Notice kind="warning">{error}</Notice></div>
  {/if}
</SettingsSection>

<style>
  .inset {
    padding: 14px 18px 0;
  }
</style>
