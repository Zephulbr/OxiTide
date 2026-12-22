<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { ArtRef, TrackRef } from "../refs";
  import type { TagBench } from "../tagBench.svelte";
  import Icon from "./Icon.svelte";
  import TagThumb from "./TagThumb.svelte";

  /// Several genres in one value: each such value with the covers of its files, an arrow, and its
  /// genres as chips. The picked ones become the files' genres, each one of its own; a value
  /// with none picked is left as it is.
  let { bench, disabled = false }: { bench: TagBench; disabled?: boolean } = $props();

  const FIRST = 40;
  const MORE = 50;
  let limit = $state(FIRST);

  const values = $derived(bench.issue?.values ?? []);
  const shown = $derived(values.slice(0, limit));

  /// Up to three different covers of the value's files.
  function covers(files: readonly TrackRef[]): ArtRef[] {
    const out = new Set<ArtRef>();
    for (const ref of files) {
      const art = bench.now.get(ref)?.art;
      if (art) out.add(art);
      if (out.size === 3) break;
    }
    return [...out];
  }
</script>

<ul class="list">
  {#each shown as value, index (index)}
    {@const picked = bench.picks[index] ?? []}
    <li>
      <TagThumb art={covers(value.files)} />
      <span class="names">
        <span class="title" id={`split-${index}`} title={value.value}>{value.value}</span>
        <span class="sub tnum">{t("tagHealth.fileCount", { count: value.count })}</span>
      </span>
      <span class="arrow"><Icon name="arrow-right" size={15} /></span>
      <span class="parts" role="group" aria-labelledby={`split-${index}`}>
        {#each value.parts ?? [] as part (part.name)}
          {@const on = picked.includes(part.name)}
          <button
            type="button"
            class="part"
            class:on
            aria-pressed={on}
            {disabled}
            onclick={() => bench.togglePick(index, part.name)}
          >
            {#if on}<Icon name="check" size={12} />{/if}{part.name}
          </button>
        {/each}
        {#if picked.length === 0}<span class="kept">{t("tagHealth.bench.stays")}</span>{/if}
      </span>
    </li>
  {/each}
  {#if values.length > shown.length}
    <li>
      <button type="button" class="more" onclick={() => (limit += MORE)}>
        {t("tagHealth.showMore", { count: Math.min(values.length - shown.length, MORE) })}
      </button>
    </li>
  {/if}
</ul>

<style>
  .list {
    max-height: 420px;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) auto minmax(0, 1.15fr);
    align-items: center;
    gap: 12px;
    padding: 8px 14px;
    border-top: 1px solid var(--line);
  }
  .names {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .title {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    color: var(--text-muted);
    font-size: 12px;
  }
  .arrow {
    display: grid;
    color: var(--accent);
  }
  .parts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
    min-width: 0;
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
    background: color-mix(in srgb, var(--accent) 17%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
    color: var(--text);
    font-weight: 600;
    text-decoration: none;
  }
  .part.on :global(svg) {
    color: var(--accent);
  }
  .more {
    grid-column: 1 / -1;
    color: var(--text-muted);
    font-size: 12px;
  }
  .more:hover {
    color: var(--text);
  }
  @container (max-width: 620px) {
    li {
      grid-template-columns: 44px minmax(0, 1fr);
    }
    .arrow {
      display: none;
    }
    .parts {
      grid-column: 2;
    }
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
