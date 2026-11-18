<script lang="ts">
  import { t } from "../i18n.svelte";

  let {
    tabs,
    active,
    onSelect,
  }: {
    tabs: readonly { key: string; label: string }[];
    active: string;
    onSelect: (key: string) => void;
  } = $props();

  let buttons = $state<(HTMLButtonElement | undefined)[]>([]);

  /// The WAI-ARIA tabs keys: the arrows, Home and End move to a tab and open
  /// it. Opening a tab asks nothing new (the answers are asked when the query
  /// runs), so the focus and the picked tab move together.
  function onKey(event: KeyboardEvent, index: number) {
    const last = tabs.length - 1;
    let target: number;
    if (event.key === "ArrowRight") target = index === last ? 0 : index + 1;
    else if (event.key === "ArrowLeft") target = index === 0 ? last : index - 1;
    else if (event.key === "Home") target = 0;
    else if (event.key === "End") target = last;
    else return;
    event.preventDefault();
    onSelect(tabs[target].key);
    buttons[target]?.focus();
  }
</script>

<div class="search-tabs" role="tablist" aria-label={t("search.tabs")}>
  {#each tabs as tab, i (tab.key)}
    <button
      bind:this={buttons[i]}
      id={`search-tab-${tab.key}`}
      type="button"
      role="tab"
      class="search-tab"
      class:active={tab.key === active}
      aria-selected={tab.key === active}
      aria-controls="search-panel"
      tabindex={tab.key === active ? 0 : -1}
      onclick={() => onSelect(tab.key)}
      onkeydown={(event) => onKey(event, i)}
    >{tab.label}</button>
  {/each}
</div>

<style>
  /* Where results come from: one underline under the picked source. The type
     chips below keep their filled pill, so the two never read as one row. */
  .search-tabs {
    display: flex;
    align-items: stretch;
    justify-content: center;
    gap: 4px;
    width: min(680px, 100%);
    margin-inline: auto;
    border-bottom: 1px solid var(--line);
  }
  .search-tab {
    position: relative;
    padding: 8px 12px 10px;
    color: var(--text-muted);
    font-size: 14px;
    transition: color var(--dur-state) var(--ease-enter);
  }
  .search-tab:hover,
  .search-tab:focus-visible {
    color: var(--text);
  }
  .search-tab.active {
    color: var(--text);
  }
  .search-tab.active::after {
    content: "";
    position: absolute;
    left: 8px;
    right: 8px;
    bottom: -1px;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
  }
  /* Forced colours drop the underline's fill, so the picked tab takes a
     Highlight frame there. */
  @media (forced-colors: active) {
    .search-tab.active {
      outline: 2px solid Highlight;
      outline-offset: -2px;
    }
  }
</style>
