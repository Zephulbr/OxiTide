<script lang="ts">
  // The preview's "Mark a problem" note (plan `2026-11-30-v2-preview-field-log.md`, FL-D6).
  // The marker is already in the field log when this opens; the note is optional.
  import { t } from "../i18n.svelte";
  import Modal from "./Modal.svelte";

  let {
    onsave,
    oncancel,
  }: {
    onsave: (note: string) => void;
    oncancel: () => void;
  } = $props();

  let note = $state("");
</script>

<Modal title={t("fieldLog.dialog.title")} onclose={oncancel}>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      onsave(note);
    }}
  >
    <p class="muted">{t("fieldLog.dialog.body")}</p>
    <label>
      {t("fieldLog.dialog.label")}
      <textarea
        bind:value={note}
        rows="3"
        maxlength="1000"
        placeholder={t("fieldLog.dialog.placeholder")}
      ></textarea>
    </label>
    <p class="actions">
      <button type="button" class="cancel" onclick={oncancel}>{t("common.close")}</button>
      <button type="submit" class="save">{t("common.save")}</button>
    </p>
  </form>
</Modal>

<style>
  p.muted {
    margin: 0 0 12px;
    color: var(--text-muted);
  }
  label {
    display: grid;
    gap: 6px;
  }
  textarea {
    width: 100%;
    padding: 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
    resize: vertical;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin: 16px 0 0;
  }
  .actions button {
    padding: 8px 16px;
    border-radius: var(--radius-control);
    font-weight: 600;
  }
  .cancel {
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .cancel:hover {
    color: var(--text);
  }
  .save {
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    color: var(--accent);
  }
  .save:hover {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    border-color: var(--accent);
  }
</style>
