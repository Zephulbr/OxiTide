<script lang="ts">
  import { tick } from "svelte";
  import type { CastQuitChoice } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "./Modal.svelte";

  /// Quitting while casting (TC-D3): stop the device (the default), leave it playing, or
  /// cancel. "Don't ask again" makes the answer the Settings choice (TC-D9).
  let {
    device,
    onanswer,
  }: { device: string; onanswer: (choice: CastQuitChoice, remember: boolean) => void } = $props();

  const uid = $props.id();
  let remember = $state(false);
  let stopButton = $state<HTMLButtonElement | null>(null);

  // The dialog opens on the default answer; the focus trap's own first pick is the
  // header's close button.
  $effect(() => {
    const button = stopButton;
    if (button) void tick().then(() => button.focus());
  });
</script>

<Modal title={t("cast.quit.title")} onclose={() => onanswer("cancel", false)}>
  <p class="message">{t("cast.quit.message", { device })}</p>
  <div class="choices">
    <button type="button" class="choice default" bind:this={stopButton} onclick={() => onanswer("stop", remember)}>
      {t("cast.quit.stop", { device })}
    </button>
    <button
      type="button"
      class="choice"
      aria-labelledby="{uid}-leave"
      aria-describedby="{uid}-leave-help"
      onclick={() => onanswer("leave", remember)}
    >
      <span id="{uid}-leave">{t("cast.quit.leave")}</span>
      <small id="{uid}-leave-help">{t("cast.quit.leaveHelp")}</small>
    </button>
  </div>
  <div class="foot">
    <label class="remember">
      <input type="checkbox" bind:checked={remember} />
      {t("cast.quit.remember")}
    </label>
    <button type="button" class="cancel" onclick={() => onanswer("cancel", false)}>{t("common.cancel")}</button>
  </div>
</Modal>

<style>
  .message {
    margin: 0 0 12px;
    max-width: 44ch;
  }
  .choices {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .choice {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-width: min(360px, 76vw);
    padding: 9px 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .choice:hover {
    background: var(--surface-3);
  }
  .choice small {
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 400;
  }
  .choice.default {
    border-color: transparent;
    background: var(--accent);
    color: var(--on-accent);
  }
  .choice.default:hover {
    background: color-mix(in srgb, var(--accent) 86%, var(--text));
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px 16px;
    margin-top: 14px;
  }
  .remember {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
    cursor: pointer;
  }
  .remember input {
    accent-color: var(--accent);
  }
  .cancel {
    padding: 8px 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text-muted);
    font-weight: 600;
  }
  .cancel:hover {
    color: var(--text);
  }
</style>
