<script lang="ts">
  import { endReached } from "../endReached";
  import { t } from "../i18n.svelte";
  import type { BenchRow } from "../tagBench";
  import type { TagBench } from "../tagBench.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import ValueChange from "./ValueChange.svelte";

  /// The songs (or albums) an open tag health row changes, each with its old and new value. The
  /// cover is the tick: a click on the row leaves it out or takes it back in. Songs that each get
  /// a value of their own have a field in place of the new value; an order of numbers changes as
  /// a whole, so its rows have no tick. The list scrolls inside the row.
  let { bench, disabled = false }: { bench: TagBench; disabled?: boolean } = $props();

  /// Rows in the DOM at first, and how many more each time the end scrolls in.
  const FIRST = 60;
  const MORE = 100;
  let limit = $state(FIRST);

  const mode = $derived(bench.mode);
  const shown = $derived(bench.rows.slice(0, limit));
  /// Whether rows can be left out one by one.
  const ticks = $derived(mode !== "set" && mode !== "locked" && bench.total > 0);
  const numbers = $derived(mode === "set" || (mode === "each" && bench.issue?.kind !== "missing_title"));
  const all = $derived(bench.ticked === bench.total);

  const picked = $derived(
    mode === "albums"
      ? t("tagHealth.bench.albums", { picked: bench.ticked, count: bench.total })
      : t("tagHealth.bench.songs", { picked: bench.ticked, count: bench.total }),
  );
</script>

{#snippet picture(row: BenchRow)}
  <span class="pic" class:empty={!row.art}>
    {#if row.art}<Cover uuid={row.art} size={80} radius={5} />{:else}<Icon name="image" size={17} />{/if}
    {#if ticks && !row.locked}<span class="tick"><Icon name="check" size={12} /></span>{/if}
  </span>
{/snippet}

{#snippet names(row: BenchRow)}
  <span class="names">
    <span class="title">{row.title}</span>
    {#if row.sub}<span class="sub">{row.sub}</span>{/if}
  </span>
{/snippet}

{#snippet change(row: BenchRow, off: boolean)}
  {#if row.locked}
    <span class="locked">
      <Icon name="lock" size={14} />{#if row.locked === "several"}{t("tagHealth.bench.several")}{/if}
    </span>
  {:else if mode === "cover"}
    {#if off}
      <ValueChange from={[null]} stays />
    {:else if row.picture}
      <span class="covers">
        <span class="pic empty"><Icon name="image" size={17} /></span>
        <Icon name="arrow-right" size={15} />
        <span class="pic">
          {#if "art" in row.picture}<Cover uuid={row.picture.art} size={80} radius={5} />
          {:else if row.picture.preview}<img src={row.picture.preview} alt="" />
          {:else}<Icon name="image" size={17} />{/if}
        </span>
      </span>
    {:else}
      <ValueChange from={[null]} to={row.next} />
    {/if}
  {:else}
    <ValueChange from={[row.old]} to={row.next} stays={off} narrow={numbers} />
  {/if}
{/snippet}

<div class="head">
  {#if ticks}
    <button type="button" class="all" role="checkbox" aria-checked={all ? "true" : bench.ticked > 0 ? "mixed" : "false"} {disabled} onclick={() => bench.toggleAll()}>
      <span class="box" class:on={all} class:some={!all && bench.ticked > 0}>{#if all}<Icon name="check" size={12} />{/if}</span>
      <span class="tnum">{picked}</span>
    </button>
    <span class="note">
      {bench.already > 0 && bench.target !== null
        ? t("tagHealth.bench.already", { count: bench.already, value: bench.target })
        : t("tagHealth.bench.hint")}
    </span>
  {:else if mode === "set"}
    <span class="tnum">{t("tagHealth.bench.whole", { count: bench.rows.length })}</span>
  {:else}
    <span class="tnum">{t("tagEditor.files", { count: bench.rows.length })}</span>
  {/if}
</div>
<div class="list">
  {#each shown as row (row.key)}
    {@const off = bench.isOff(row.key)}
    {#if mode === "each" && !row.locked}
      <div class="row" class:off>
        <button
          type="button"
          class="cover-tick"
          role="checkbox"
          aria-checked={!off}
          aria-label={row.title}
          {disabled}
          onclick={() => bench.toggle(row.key)}
        >{@render picture(row)}</button>
        {@render names(row)}
        <span class="own">
          <ValueChange from={[row.old]} stays={off} narrow={numbers} />
          {#if !off}
            <Icon name="arrow-right" size={15} />
            <input
              class:number={numbers}
              value={row.next ?? ""}
              inputmode={numbers ? "numeric" : undefined}
              aria-label={row.title}
              {disabled}
              oninput={(event) => bench.typeOwn(row.key, event.currentTarget.value)}
            />
          {/if}
        </span>
      </div>
    {:else if ticks && !row.locked}
      <button type="button" class="row" class:off role="checkbox" aria-checked={!off} {disabled} onclick={() => bench.toggle(row.key)}>
        {@render picture(row)}
        {@render names(row)}
        <span class="what">{@render change(row, off)}</span>
      </button>
    {:else}
      <div class="row" class:off={row.locked !== null}>
        {@render picture(row)}
        {@render names(row)}
        <span class="what">{@render change(row, false)}</span>
      </div>
    {/if}
  {/each}
  {#if bench.rows.length > shown.length}
    <div class="sentinel" aria-hidden="true" use:endReached={{ key: limit, onEnd: () => (limit += MORE) }}></div>
  {/if}
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 36px;
    padding: 7px 14px;
    border-top: 1px solid var(--line);
    background: var(--surface-sunken);
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .all {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 9px;
    padding: 0;
    color: var(--text);
    font: inherit;
    font-weight: 600;
  }
  .box {
    display: grid;
    place-items: center;
    width: 17px;
    height: 17px;
    border-radius: 5px;
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--text) 40%, transparent);
    color: var(--on-accent);
  }
  .box.on {
    background: var(--accent);
    box-shadow: none;
  }
  .box.some {
    background: color-mix(in srgb, var(--accent) 45%, transparent);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .note {
    min-width: 0;
    margin-left: auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* About five rows and a bit of the next, so it shows there is more. */
  .list {
    max-height: 302px;
    overflow-x: hidden;
    overflow-y: auto;
  }
  .row {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 7px 14px;
    border-top: 1px solid var(--line);
    color: var(--text);
    font: inherit;
    text-align: left;
  }
  button.row:hover:not(:disabled) {
    background: var(--surface-2);
  }
  /* The list clips an outline drawn outside its rows. */
  button.row:focus-visible {
    outline-offset: -2px;
  }
  .cover-tick {
    display: block;
    padding: 0;
    border-radius: 6px;
  }
  .pic {
    position: relative;
    display: block;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 5px;
    box-shadow: var(--shadow-cover);
  }
  .pic.empty {
    display: grid;
    place-items: center;
    border: 1px dashed color-mix(in srgb, var(--text) 30%, transparent);
    box-shadow: none;
    color: var(--text-muted);
  }
  .pic img {
    display: block;
    width: 100%;
    height: 100%;
    border-radius: 5px;
    object-fit: cover;
  }
  /* The tick sits on the cover's corner, cut out of it by the page's own colour. */
  .tick {
    position: absolute;
    right: -5px;
    bottom: -5px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--bg);
    color: var(--on-accent);
  }
  .off .tick {
    background: var(--bg);
    box-shadow: 0 0 0 1.5px var(--text-muted);
  }
  .off .tick :global(svg) {
    visibility: hidden;
  }
  .off .pic :global(.cover) {
    filter: grayscale(1);
    opacity: 0.5;
  }
  .names {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .title,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-weight: 600;
  }
  .off .title {
    color: var(--text-muted);
  }
  .sub {
    color: var(--text-muted);
    font-size: 12px;
  }
  .what,
  .own,
  .covers {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 7px;
    min-width: 0;
  }
  .own > :global(svg),
  .covers > :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .own input {
    width: 250px;
    min-width: 0;
    padding: 4px 9px;
    border: 1px solid color-mix(in srgb, var(--accent) 55%, transparent);
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    font-weight: 600;
  }
  .own input.number {
    width: 62px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .locked {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .sentinel {
    height: 1px;
  }
  @container (max-width: 620px) {
    .row {
      grid-template-columns: 40px minmax(0, 1fr);
    }
    .what,
    .own {
      grid-column: 2;
      justify-content: flex-start;
    }
    .own input {
      flex: 1 1 auto;
      width: auto;
    }
    .own input.number {
      flex: none;
      width: 62px;
    }
    .note {
      display: none;
    }
  }
  @media (forced-colors: active) {
    .box,
    .tick {
      border: 1px solid ButtonText;
    }
    .box.on,
    .row:not(.off) .tick {
      forced-color-adjust: none;
      background: Highlight;
      color: HighlightText;
    }
  }
</style>
