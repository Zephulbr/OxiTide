<script lang="ts">
  import type { Snippet } from "svelte";
  import type { MenuItem } from "../../menu.svelte";
  import { menu } from "../../menu.svelte";
  import Icon, { type IconName } from "../Icon.svelte";

  /// One row of the Backups and Earlier OxiTide data cards (BK-D13, BK-D14): a neutral icon,
  /// a line that says what it is over a line of facts, a lock with its reason, a button and a
  /// menu.
  let {
    icon,
    tone = "plain",
    title,
    facts,
    flag = "",
    lock = null,
    action,
    more,
  }: {
    icon: IconName;
    tone?: "plain" | "special" | "ok" | "warn";
    title: string;
    facts?: string;
    /// Said before the facts, in the warning colour.
    flag?: string;
    /// Why it can't be deleted.
    lock?: string | null;
    action?: Snippet;
    /// The menu's name and what it holds, read when it opens.
    more?: { label: string; items: () => MenuItem[] };
  } = $props();

  function openMenu(event: MouseEvent) {
    const button = event.currentTarget as HTMLElement;
    const rect = button.getBoundingClientRect();
    menu.show(rect.right, rect.bottom + 4, more?.items() ?? [], button, { align: "end" });
  }
</script>

<li class="row">
  <span class="lead {tone}" aria-hidden="true"><Icon name={icon} size={15} /></span>
  <div class="text">
    <span class="title">{title}</span>
    {#if flag || facts}
      <span class="facts">{#if flag}<span class="flag">{flag}</span>{facts ? " · " : ""}{/if}{facts}</span>
    {/if}
  </div>
  {#if lock || action || more}
    <div class="actions">
      {#if lock}
        <span class="lock" role="img" aria-label={lock} title={lock}><Icon name="lock" size={14} /></span>
      {/if}
      {@render action?.()}
      {#if more}
        <button class="more" aria-haspopup="menu" aria-label={more.label} title={more.label} onclick={openMenu}>
          <Icon name="ellipsis" size={16} />
        </button>
      {/if}
    </div>
  {/if}
</li>

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
    padding: 9px 18px;
  }
  .lead {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .lead.special {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  .lead.ok {
    background: color-mix(in srgb, var(--success) 12%, transparent);
    color: var(--success);
  }
  .lead.warn {
    background: color-mix(in srgb, var(--warning) 14%, transparent);
    color: var(--warning);
  }
  .text {
    display: flex;
    flex: 1 1 240px;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .title {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }
  .facts {
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }
  .flag {
    color: var(--warning);
  }
  .actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }
  .lock {
    display: grid;
    place-items: center;
    width: 22px;
    color: var(--text-muted);
  }
  .more {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .more:hover {
    background: var(--surface-3);
    color: var(--text);
  }
</style>
