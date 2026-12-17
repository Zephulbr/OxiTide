<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { t } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// The line in Arrange sidebar's lists (SB-D7, SB-D11): what sits above it shows, what sits
  /// below goes under Show more. A source's pages and OxiTide's playlists share it. The caller
  /// passes its own handlers and data attribute (drag, Alt+Up/Down, focus lookup).
  let { lifted = false, ...rest }: HTMLButtonAttributes & { lifted?: boolean } = $props();
</script>

<button class="line-row" class:lifted aria-label={t("nav.collection.lineLabel")} {...rest}>
  <span class="rule"></span>
  <span class="rule-label">{t("nav.collection.hiddenBelow")}</span>
  <span class="rule"></span>
  <Icon name="grip-vertical" size={16} />
</button>

<style>
  .line-row {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 33px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--accent);
    text-align: left;
    cursor: grab;
  }
  .line-row > :global(svg) {
    flex-shrink: 0;
    opacity: 0.7;
  }
  .line-row:hover,
  .line-row:focus-visible,
  .line-row.lifted {
    background: var(--surface-2);
  }
  .line-row.lifted {
    box-shadow: var(--shadow-panel);
  }
  :global(.dragging) .line-row {
    cursor: grabbing;
  }
  :global(.dragging) .line-row:not(.lifted):hover {
    background: none;
  }
  .rule {
    flex: 1;
    height: 2px;
    border-radius: 1px;
    background: currentColor;
    opacity: 0.55;
  }
  .rule-label {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
</style>
