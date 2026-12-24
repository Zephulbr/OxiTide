<script lang="ts">
  import { t } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// The start after a cast was left playing, or a crash (TC-D11): the device was found,
  /// so the user says whether to take it up again. It has no dismiss: one of the two
  /// answers ends it.
  let { device, onanswer }: { device: string; onanswer: (reconnect: boolean) => void } = $props();
</script>

<div class="reattach" role="status">
  <Icon name="cast" size={16} />
  <p>{t("cast.reattach.question", { device })}</p>
  <span class="actions">
    <button type="button" class="primary" onclick={() => onanswer(true)}>{t("cast.reattach.reconnect")}</button>
    <button type="button" onclick={() => onanswer(false)}>{t("cast.reattach.stop")}</button>
  </span>
</div>

<style>
  /* The notice rows' recipe (NoticeArea), with two buttons in place of the dismiss. */
  .reattach {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 10px;
    padding: 10px 10px 10px 12px;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background:
      linear-gradient(var(--surface-3), var(--surface-3)) padding-box,
      var(--edge-lit) border-box;
    backdrop-filter: blur(var(--glass-blur)) var(--glass-frost,);
    box-shadow: var(--shadow-panel);
    color: var(--text);
    font-size: 13px;
    line-height: 1.5;
  }
  .reattach > :global(svg) {
    flex: none;
    color: var(--accent);
  }
  p {
    flex: 1 1 180px;
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  button {
    padding: 5px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--text) 10%, transparent);
    color: var(--text);
    font-weight: 600;
  }
  button.primary {
    border-color: transparent;
    background: var(--accent);
    color: var(--on-accent);
  }
</style>
