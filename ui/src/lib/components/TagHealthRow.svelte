<script lang="ts">
  import type { Snippet } from "svelte";
  import type { ArtRef } from "../refs";
  import { t } from "../i18n.svelte";
  import { menu, type MenuItem } from "../menu.svelte";
  import Icon from "./Icon.svelte";
  import TagThumb from "./TagThumb.svelte";

  /// One row of the tag health page (V2-D40): the cover, what it is about, the values found (or
  /// a line saying what is missing), the one action that leads and a menu with the rest. The
  /// row opens to its details when it has any. Titles and values are tag values: text only.
  let {
    title,
    sub = "",
    art,
    values = [],
    more = 0,
    evidence = "",
    open = null,
    onToggle,
    menuItems,
    action,
    detail,
  }: {
    title: string;
    /// Who or what kind of thing, in small print beside the title.
    sub?: string;
    art: readonly ArtRef[];
    /// The values as chips; `keep` marks the one the fix writes.
    values?: readonly { text: string; count?: number; keep?: boolean; unset?: boolean }[];
    /// Values that are not shown.
    more?: number;
    /// The line under the title when there are no values.
    evidence?: string;
    /// Whether the details are open; `null` for a row with none.
    open?: boolean | null;
    onToggle?: () => void;
    menuItems: () => MenuItem[];
    action?: Snippet<[string]>;
    detail?: Snippet;
  } = $props();

  const id = $props.id();

  function openMenu(event: MouseEvent) {
    const button = event.currentTarget as HTMLElement;
    const rect = button.getBoundingClientRect();
    menu.show(rect.right, rect.bottom + 4, menuItems(), button, { align: "end" });
  }
</script>

{#snippet what()}
  <TagThumb {art} />
  <span class="text">
    <span class="line">
      <span class="label" id={`${id}-title`}>{title}</span>
      {#if sub}<span class="sub">{sub}</span>{/if}
      {#if open !== null}<span class="fold"><Icon name={open ? "chevron-up" : "chevron-down"} size={14} /></span>{/if}
    </span>
    {#if values.length > 0}
      <span class="values">
        {#each values as value, index (index)}
          <span class="value" class:keep={value.keep} class:unset={value.unset}>
            {#if value.keep}<Icon name="check" size={12} />{/if}
            <span class="value-text">{value.text}</span>
            {#if value.count !== undefined}<span class="value-count tnum">{value.count}</span>{/if}
          </span>
        {/each}
        {#if more > 0}<span class="value">{t("tagHealth.more", { count: more })}</span>{/if}
      </span>
    {:else if evidence}
      <span class="evidence">{evidence}</span>
    {/if}
  </span>
{/snippet}

<div class="row" class:open>
  {#if open === null}
    <div class="row-main">{@render what()}</div>
  {:else}
    <button type="button" class="row-main" aria-expanded={open} aria-labelledby={`${id}-title`} onclick={() => onToggle?.()}>
      {@render what()}
    </button>
  {/if}
  <div class="actions">
    {@render action?.(`${id}-title`)}
    <button
      type="button"
      class="dots"
      aria-label={t("detail.moreActions")}
      title={t("detail.moreActions")}
      aria-describedby={`${id}-title`}
      aria-haspopup="menu"
      onclick={openMenu}
    >
      <Icon name="ellipsis" size={16} />
    </button>
  </div>
  {#if open && detail}<div class="detail">{@render detail()}</div>{/if}
</div>

<style>
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 2px 12px;
    padding: 4px 8px 4px 12px;
  }
  .row:hover,
  .row.open {
    background: var(--surface-2);
  }
  .row-main {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 6px 0;
    color: var(--text);
    font: inherit;
    text-align: left;
  }
  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  .line {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    color: var(--text-muted);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fold {
    display: inline-flex;
    flex: none;
    align-self: center;
    color: var(--text-muted);
    opacity: 0.7;
  }
  .row:hover .fold,
  .row.open .fold {
    opacity: 1;
  }
  .evidence {
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .values {
    display: flex;
    flex-wrap: wrap;
    gap: 5px 6px;
    min-width: 0;
  }
  /* A value found in the files: a small well, its number of files after it. The one the fix
     writes has the accent's outline and a check. */
  .value {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    padding: 2px 8px;
    border-radius: 6px;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
    color: var(--text-muted);
    font-size: 12px;
  }
  .value-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .value-count {
    flex: none;
    font-weight: 700;
    opacity: 0.8;
  }
  .value.keep {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 60%, transparent);
    color: var(--text);
  }
  .value.keep :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .value.unset .value-text {
    font-style: italic;
  }
  .actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    min-width: 0;
  }
  .dots {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .dots:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  .detail {
    grid-column: 1 / -1;
    padding: 2px 0 10px 56px;
  }
  /* Narrow column: the actions drop under the text (a container query, not a JS width). */
  @container (max-width: 560px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
    }
    .actions {
      justify-content: flex-start;
      padding: 0 0 6px 56px;
    }
  }
  @media (forced-colors: active) {
    .value {
      border: 1px solid GrayText;
    }
    .value.keep {
      border-color: Highlight;
    }
  }
</style>
