<script lang="ts">
  // Settings → Developer, mounted only in dev builds (`import.meta.env.DEV`):
  // play an update through the real store, badge and sheet with the bundled
  // notes and a fake download, or open What's new (update flow spec §5, tier
  // A). Restart opens What's new instead of installing.
  import { api } from "../api";
  import { t } from "../i18n.svelte";
  import { fakeBackend, simulation, type SimulatedKind } from "../updateSimulation";
  import { updates } from "../updates.svelte";
  import Button from "./settings/Button.svelte";
  import SettingRow from "./settings/SettingRow.svelte";
  import SettingsSection from "./settings/SettingsSection.svelte";

  let current = $state("");

  $effect(() => {
    api
      .getUpdateSupport()
      .then((support) => (current = support.current_version))
      .catch(() => {});
  });

  function simulate(kind: SimulatedKind) {
    const { info, after } = simulation(kind, current);
    updates.simulate(info, (restart) => fakeBackend(info, restart), after);
  }
</script>

<SettingsSection title={t("settings.section.developer")} icon="flask-conical">
  {#snippet actions()}<span class="tag">{t("settings.developer.badge")}</span>{/snippet}
  <SettingRow label={t("settings.developer.simulate.label")} description={t("settings.developer.simulate.help")}>
    <Button disabled={!current} onclick={() => simulate("minor")}>{t("settings.developer.simulate.minor")}</Button>
    <Button disabled={!current} onclick={() => simulate("major")}>{t("settings.developer.simulate.major")}</Button>
  </SettingRow>
  <SettingRow label={t("settings.developer.whatsNew.label")} description={t("settings.developer.whatsNew.help")}>
    <Button
      icon="sparkles"
      disabled={!current}
      onclick={() => updates.showWhatsNew(simulation("minor", current).after)}
    >{t("settings.developer.show")}</Button>
  </SettingRow>
</SettingsSection>

<style>
  .tag {
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
</style>
