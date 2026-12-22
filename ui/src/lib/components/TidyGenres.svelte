<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { TagFix } from "../tagFix.svelte";
  import { mostlyBy } from "../tagFixView";
  import { joinNames } from "../tagHealthIssues";
  import Icon from "./Icon.svelte";

  /// *Tidy genres*: every value that lists several genres, with its genres as chips to pick.
  /// The picked ones become the files' genres, each one of its own; a value with none picked
  /// is left as it is.
  let { fix }: { fix: TagFix } = $props();

  const FIRST = 40;
  const MORE = 50;
  let limit = $state(FIRST);

  const values = $derived(fix.issues[0]?.values ?? []);
  const shown = $derived(values.slice(0, limit));
  const saving = $derived(fix.phase === "saving");
</script>

<ul class="list">
  {#each shown as value, index (index)}
    {@const picked = fix.picks[index] ?? []}
    {@const by = mostlyBy(value.files, fix.now)}
    <li>
      <span class="names">
        <span class="title" id={`tidy-${index}`}>{value.value}</span>
        <span class="sub">
          <span class="tnum">{t("tagHealth.fileCount", { count: value.count })}</span>
          {#if by.length > 0}<span class="by">{joinNames(by)}</span>{/if}
        </span>
      </span>
      <span class="parts" role="group" aria-labelledby={`tidy-${index}`}>
        {#if picked.length === 0}<span class="kept">{t("tagHealth.tidy.leftAsIs")}</span>{/if}
        {#each value.parts ?? [] as part (part.name)}
          {@const on = picked.includes(part.name)}
          <button
            type="button"
            class="part"
            class:on
            aria-pressed={on}
            disabled={saving}
            onclick={() => fix.togglePick(index, part.name)}
          >
            {#if on}<Icon name="check" size={12} />{/if}{part.name}
          </button>
        {/each}
      </span>
    </li>
  {/each}
</ul>
{#if values.length > shown.length}
  <button type="button" class="link" onclick={() => (limit += MORE)}>
    {t("tagHealth.showMore", { count: Math.min(values.length - shown.length, MORE) })}
  </button>
{/if}

<style>
  .list {
    margin: 12px 0 0;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 14px;
    padding: 9px 12px;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  li:nth-child(even) {
    background: color-mix(in srgb, var(--surface-2) 55%, transparent);
  }
  .names {
    display: flex;
    flex: 1 1 200px;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .title {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .sub {
    display: flex;
    gap: 8px;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .sub .tnum {
    flex: none;
  }
  .by {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .parts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    margin-left: auto;
  }
  .kept {
    color: var(--text-muted);
    font-size: 12px;
  }
  /* A genre: picked, an accent outline and a check; dropped, a well with its name struck. */
  .part {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 26px;
    padding: 0 10px;
    border-radius: 999px;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
    color: var(--text-muted);
    font-size: 12.5px;
    text-decoration: line-through;
    text-decoration-color: color-mix(in srgb, var(--text) 32%, transparent);
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  .part:hover:not(:disabled) {
    color: var(--text);
  }
  .part.on {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
    color: var(--text);
    text-decoration: none;
  }
  .part.on :global(svg) {
    color: var(--accent);
  }
  .link {
    margin-top: 10px;
    color: var(--text-muted);
    font-size: 12px;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .link:hover {
    color: var(--text);
  }
  @media (forced-colors: active) {
    .part {
      border: 1px solid GrayText;
    }
    .part.on {
      border-color: Highlight;
    }
  }
</style>
