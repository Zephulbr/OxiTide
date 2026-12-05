<script lang="ts">
  import type { Snippet } from "svelte";

  /// The footer of a form dialog (`Modal` with `form`): what the job is doing on the left,
  /// the buttons on the right, under a `--line` rule. It stays in view while the form above
  /// it scrolls. The buttons are the shared `Button` (the `.tool-btn` recipe), so a dialog's
  /// Cancel and Save look like every other button in the app.
  let { status, children }: { status?: Snippet; children: Snippet } = $props();
</script>

<footer class="footer">
  {#if status}<div class="status">{@render status()}</div>{/if}
  <div class="actions">{@render children()}</div>
</footer>

<style>
  .footer {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    margin-top: 16px;
    padding-top: 14px;
    border-top: 1px solid var(--line);
  }
  .status {
    flex: 1 1 200px;
    min-width: 0;
    font-size: 12px;
    line-height: 1.4;
  }
  .status :global(p) {
    margin: 0;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-left: auto;
  }
</style>
