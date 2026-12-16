<script lang="ts">
  import { onMount, tick } from "svelte";
  import { t } from "../i18n.svelte";
  import { LINE, toRows, type SidebarLayout, type SourcesView } from "../sidebarLayout.svelte";
  import { pageCatalog } from "../sidebarPages";
  import { createSortable } from "../sortable.svelte";
  import { sources, type SourceEntry } from "../sources.svelte";
  import { sourceStatus } from "../sourceStatus";
  import Icon from "./Icon.svelte";
  import SourceMarker from "./SourceMarker.svelte";

  /// Arrange sidebar (spec 2026-12-09 sidebar sources, SB-D7): one mode for the whole sources
  /// block. Drag a source (or Alt+Up/Down) to move it, which writes the sources' order; the eye
  /// hides it from the sidebar; opening a source arranges its pages with the line, as My
  /// Collection's edit mode did. It also picks Stacked or Switcher. Esc or Done ends it.
  let {
    list,
    hidden,
    view,
    layout,
    initialOpen,
    nowSource,
    playing = false,
    onMoveSource,
    onDone,
  }: {
    /// Every source the sidebar can show, hidden ones included, in order.
    list: readonly SourceEntry[];
    hidden: readonly string[];
    view: SourcesView;
    layout: SidebarLayout;
    /// The source whose pages show at the start (the open one).
    initialOpen: string | null;
    /// The source that shows the record: the current track's (playing or paused), or null while
    /// a listed playlist row holds it (one record in the sidebar, SB-D6).
    nowSource: string | null;
    /// Playback is running (turns the record).
    playing?: boolean;
    /// Moves a source within `list`; the caller writes the full order.
    onMoveSource: (from: number, to: number) => void;
    onDone: () => void;
  } = $props();

  let expanded = $state<string | null>(null);
  let doneButton = $state<HTMLButtonElement | null>(null);
  let sourceListEl = $state<HTMLElement | null>(null);
  let pageListEl = $state<HTMLElement | null>(null);
  let announce = $state("");

  onMount(() => {
    expanded = initialOpen;
    doneButton?.focus();
  });

  const expandedEntry = $derived(list.find((entry) => entry.key === expanded) ?? null);

  function nameOf(entry: SourceEntry): string {
    return entry.kind === "local" ? t("source.local") : entry.name;
  }

  // ---- Sources ----

  const sourceSort = createSortable({
    list: () => sourceListEl,
    onMove: (from, to) => {
      const entry = list[from];
      onMoveSource(from, to);
      announce = t("nav.arrange.sourceMoved", { source: nameOf(entry), position: to + 1, total: list.length });
    },
  });

  function toggle(key: string) {
    if (sourceSort.dragged) return;
    expanded = expanded === key ? null : key;
  }

  async function onSourceKey(event: KeyboardEvent, index: number) {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    const to = index + (event.key === "ArrowUp" ? -1 : 1);
    if (to < 0 || to >= list.length) return;
    const entry = list[index];
    onMoveSource(index, to);
    await tick();
    announce = t("nav.arrange.sourceMoved", { source: nameOf(entry), position: to + 1, total: list.length });
    sourceListEl?.querySelector<HTMLElement>(`[data-source-row="${entry.key}"]`)?.focus();
  }

  // ---- The open source's pages, with the line ----

  const rows = $derived(expandedEntry ? toRows(layout.pages(expandedEntry.key, expandedEntry.kind)) : []);
  const lineIndex = $derived(rows.indexOf(LINE));
  const catalog = $derived(expandedEntry ? pageCatalog(expandedEntry.kind) : undefined);

  function rowLabel(row: string): string {
    return row === LINE ? t("nav.collection.line") : (catalog?.pages[row]?.label ?? row);
  }

  function rowState(index: number): "line" | "shown" | "hidden" {
    if (index === lineIndex) return "line";
    return index < lineIndex ? "shown" : "hidden";
  }

  function movePage(from: number, to: number) {
    if (!expandedEntry) return;
    const row = rows[from];
    layout.movePage(expandedEntry.key, expandedEntry.kind, from, to);
    const now = rows.indexOf(row);
    announce = t("nav.collection.moved", { item: rowLabel(row), position: now + 1, total: rows.length, state: rowState(now) });
  }

  const pageSort = createSortable({ list: () => pageListEl, onMove: movePage });

  async function onPageKey(event: KeyboardEvent, index: number) {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    event.stopPropagation();
    const to = index + (event.key === "ArrowUp" ? -1 : 1);
    if (to < 0 || to >= rows.length) return;
    const row = rows[index];
    movePage(index, to);
    await tick();
    pageListEl?.querySelector<HTMLElement>(`[data-page-row="${row}"]`)?.focus();
  }

  // ---- Stacked or Switcher: a radio pair, the arrows switch ----

  const VIEWS: readonly SourcesView[] = ["stacked", "switcher"];

  async function onViewKey(event: KeyboardEvent) {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    const next = view === "stacked" ? "switcher" : "stacked";
    layout.setView(next);
    await tick();
    document.querySelector<HTMLElement>(`[data-view="${next}"]`)?.focus();
  }

  function onKey(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    onDone();
  }

  $effect(() => () => {
    sourceSort.cancel();
    pageSort.cancel();
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="arrange" onkeydown={onKey}>
  <div class="bar">
    <span class="title">{t("nav.arrange.title")}</span>
    <button class="mini" onclick={() => layout.reset()} title={t("nav.collection.reset")} aria-label={t("nav.arrange.resetLabel")}>
      <Icon name="undo-2" size={16} />
    </button>
    <button class="mini done" bind:this={doneButton} onclick={onDone} title={t("common.done")} aria-label={t("nav.arrange.doneLabel")}>
      <Icon name="check" size={16} />
    </button>
  </div>

  <div class="view-pick">
    <span id="arrange-view-label">{t("nav.arrange.view")}</span>
    <div class="seg" role="radiogroup" aria-labelledby="arrange-view-label">
      {#each VIEWS as option (option)}
        <button
          role="radio"
          data-view={option}
          class:on={view === option}
          aria-checked={view === option}
          tabindex={view === option ? 0 : -1}
          onclick={() => layout.setView(option)}
          onkeydown={onViewKey}
        >{option === "stacked" ? t("nav.arrange.stacked") : t("nav.arrange.switcher")}</button>
      {/each}
    </div>
  </div>

  <p class="hint" id="arrange-hint">{t("nav.arrange.hint")}</p>

  <ul
    class="sources"
    class:dragging={sourceSort.dragging !== null}
    class:settling={sourceSort.settling}
    bind:this={sourceListEl}
    aria-label={t("nav.sources")}
  >
    {#each list as entry, i (entry.key)}
      {@const isHidden = hidden.includes(entry.key)}
      {@const open = expanded === entry.key}
      {@const status = sourceStatus(entry.state, entry.message, sources.activity(entry.key), nowSource === entry.key, playing)}
      <li class="slot" data-slot class:lifted={sourceSort.dragging?.from === i} style:transform={sourceSort.transform(i)}>
        <div class="source-row" class:hidden-source={isHidden}>
          <button
            class="grab"
            data-source-row={entry.key}
            aria-expanded={open}
            aria-label={t("nav.arrange.sourceLabel", { source: nameOf(entry), hidden: isHidden ? "yes" : "no" })}
            aria-describedby="arrange-hint"
            onpointerdown={(event) => sourceSort.press(event, i)}
            onclick={() => toggle(entry.key)}
            onkeydown={(event) => onSourceKey(event, i)}
          >
            <SourceMarker marker={status.marker} progress={status.progress} running={playing} icon={pageCatalog(entry.kind)?.icon} />
            <span class="name">{nameOf(entry)}</span>
            <Icon name={open ? "chevron-down" : "chevron-right"} size={15} />
          </button>
          <button
            class="mini eye"
            aria-pressed={!isHidden}
            aria-label={t("nav.arrange.showSource", { source: nameOf(entry) })}
            title={t("nav.arrange.showSource", { source: nameOf(entry) })}
            onclick={() => layout.setHidden(entry.key, !isHidden)}
          >
            <Icon name={isHidden ? "eye-off" : "eye"} size={16} />
          </button>
          <span class="grip" aria-hidden="true" onpointerdown={(event) => sourceSort.press(event, i)}>
            <Icon name="grip-vertical" size={16} />
          </span>
        </div>
        {#if open && catalog}
          <ul
            class="pages"
            class:dragging={pageSort.dragging !== null}
            class:settling={pageSort.settling}
            bind:this={pageListEl}
            aria-label={t("nav.sourcePages", { source: nameOf(entry) })}
          >
            {#each rows as row, j (row)}
              <li class="slot" data-slot class:lifted={pageSort.dragging?.from === j} style:transform={pageSort.transform(j)}>
                {#if row === LINE}
                  <button
                    class="page-row line-row"
                    data-page-row={row}
                    aria-label={t("nav.collection.lineLabel")}
                    aria-describedby="arrange-hint"
                    onpointerdown={(event) => pageSort.press(event, j)}
                    onkeydown={(event) => onPageKey(event, j)}
                  >
                    <span class="rule"></span>
                    <span class="rule-label">{t("nav.collection.hiddenBelow")}</span>
                    <span class="rule"></span>
                    <Icon name="grip-vertical" size={16} />
                  </button>
                {:else}
                  {@const page = catalog.pages[row]}
                  <button
                    class="page-row"
                    class:below={j > lineIndex}
                    data-page-row={row}
                    aria-label={t("nav.collection.rowLabel", { item: page.label, state: j < lineIndex ? "shown" : "hidden" })}
                    aria-describedby="arrange-hint"
                    onpointerdown={(event) => pageSort.press(event, j)}
                    onkeydown={(event) => onPageKey(event, j)}
                  >
                    <Icon name={page.icon} />
                    <span class="label">{page.label}</span>
                    <Icon name="grip-vertical" size={16} />
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </li>
    {/each}
  </ul>
  <div class="sr-only" aria-live="polite">{announce}</div>
</div>

<style>
  .arrange {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  /* The mode's bar: its name with Reset and Done, on an accent-edged plate. */
  .bar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 5px 5px 5px 10px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 24%, transparent);
    color: var(--text);
    font-size: 13px;
    font-weight: 700;
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  .mini {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .mini:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .mini.done {
    color: var(--accent);
  }
  .view-pick {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 6px;
    margin: 8px 2px 2px 9px;
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
  }
  .seg {
    display: flex;
    padding: 2px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .seg button {
    padding: 3px 8px;
    border-radius: calc(var(--radius-control) - 2px);
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 700;
  }
  .seg button.on {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--text);
  }
  @media (forced-colors: active) {
    .seg button.on {
      outline: 1px solid Highlight;
    }
  }
  .hint {
    margin: 6px 9px 4px;
    color: var(--text-muted);
    font-size: 12px;
    line-height: 1.4;
  }

  .sources,
  .pages {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
    user-select: none;
    touch-action: none;
  }
  .pages {
    gap: 2px;
    margin: 4px 0 2px 8px;
  }
  .slot {
    position: relative;
    transition: transform var(--dur-micro) var(--ease-enter);
  }
  .settling > .slot,
  .slot.lifted {
    transition: none;
  }
  .slot.lifted {
    z-index: 1;
  }

  /* A source: a raised row with its marker slot, name, eye and grip. */
  .source-row {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 36px;
    padding-right: 4px;
    border-radius: var(--radius-control);
    background: var(--surface-1);
    box-shadow: inset 0 0 0 1px var(--line);
    color: var(--text);
  }
  .source-row.hidden-source .grab,
  .source-row.hidden-source .grip {
    opacity: 0.55;
  }
  .slot.lifted > .source-row {
    background: var(--surface-2);
    box-shadow:
      inset 0 0 0 1px color-mix(in srgb, var(--accent) 35%, transparent),
      var(--shadow-panel);
  }
  .grab {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 11px;
    min-width: 0;
    height: 100%;
    padding: 0 6px 0 9px;
    border-radius: var(--radius-control);
    color: inherit;
    text-align: left;
    cursor: grab;
  }
  .grab > :global(svg) {
    flex: none;
    color: var(--text-muted);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-size: 11.5px;
    font-weight: 800;
    letter-spacing: 0.14em;
    text-overflow: ellipsis;
    text-transform: uppercase;
    white-space: nowrap;
  }
  .grip {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    color: var(--text-muted);
    cursor: grab;
  }
  .dragging .grab,
  .dragging .grip,
  .dragging .page-row {
    cursor: grabbing;
  }

  /* A page: My Collection's edit row. */
  .page-row {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    height: 33px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
    cursor: grab;
  }
  .page-row > :global(svg:first-child) {
    flex-shrink: 0;
    width: 20px;
    height: 20px;
  }
  .page-row > :global(svg:last-child) {
    flex-shrink: 0;
    opacity: 0.7;
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .page-row.below {
    opacity: 0.6;
  }
  .page-row:hover,
  .page-row:focus-visible {
    background: var(--surface-2);
    color: var(--text);
    opacity: 1;
  }
  .pages.dragging .page-row:hover {
    background: none;
  }
  .slot.lifted > .page-row,
  .pages.dragging .slot.lifted > .page-row:hover {
    background: var(--surface-2);
    color: var(--text);
    opacity: 1;
    box-shadow: var(--shadow-panel);
  }
  .line-row {
    gap: 8px;
    color: var(--accent);
  }
  .line-row:hover,
  .line-row:focus-visible,
  .slot.lifted > .line-row {
    color: var(--accent);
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
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    .slot {
      transition: none;
    }
  }
</style>
