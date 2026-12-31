<script lang="ts">
  import { api } from "../api";
  import { t } from "../i18n.svelte";
  import { outputDevices } from "../outputDeviceStore.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";

  /// The question before an output that would play louder than now
  /// (`raisesVolume`): in Settings and in the player bar's quality menu.
  let {
    onyes,
    oncancel,
    onerror,
  }: {
    onyes: () => void;
    oncancel: () => void;
    /// "Don't show again" could not be saved.
    onerror: (error: unknown) => void;
  } = $props();

  function confirm(optedOut: boolean) {
    if (optedOut) {
      const list = outputDevices.list;
      if (list) outputDevices.set({ ...list, volume_warning: false });
      api.setExclusiveVolumeWarning(false).catch(onerror);
    }
    onyes();
  }
</script>

<ConfirmDialog
  title={t("settings.exclusiveVolume.title")}
  message={t("settings.exclusiveVolume.message")}
  confirmLabel={t("settings.exclusiveVolume.confirm")}
  destructive={false}
  optOutLabel={t("settings.dontShowAgain")}
  onconfirm={confirm}
  {oncancel}
/>
