<script lang="ts">
  import { onMount, tick, type Snippet } from "svelte";
  import { t } from "../i18n.svelte";
  import { LINE, OWN_SECTION, sectionRows, toRows, type SidebarLayout, type SourcesView } from "../sidebarLayout.svelte";
  import { pageCatalog } from "../sidebarPages";
  import { createSortable } from "../sortable.svelte";
  import { sources, type SourceEntry } from "../sources.svelte";
  import { showsCurrent, sourceStatus } from "../sourceStatus";
  import type { CollectionTree } from "../collection.svelte";
  import { playlistRecency } from "../playlistRecency.svelte";
  import { shownEntries } from "../playlistSort";
  import { playlistView } from "../playlistView.svelte";
  import ArrangeLine from "./ArrangeLine.svelte";
  import Icon from "./Icon.svelte";
  import Segmented from "./settings/Segmented.svelte";
  import SourceMarker from "./SourceMarker.svelte";
  import TreeLineArrange from "./TreeLineArrange.svelte";

  /// Arrange sidebar's sections (spec 2026-12-09 sidebar sources, SB-D7): the sources and
  /// OxiTide's playlists (2026-12-17), in one list. Drag a section (or Alt+Up/Down) to move it,
  /// which writes the sources' order and the playlists' place; the eye hides it from the
  /// sidebar; opening a source arranges its pages with the line, as My Collection's edit mode
  /// did, and opening the playlists arranges their pins and line (`ownBody`). It also picks
  /// Stacked or Switcher, and what the Switcher's keys show. The mode's bar (Reset, Done) and
  /// Esc are the sidebar's.
  let {
    list,
    hidden,
    view,
    layout,
    initialOpen,
    nowSource,
    recordHeld = false,
    playing = false,
    collection,
    onMoveSection,
    ownBody,
  }: {
    /// TIDAL's playlist tree, whose line arranges with TIDAL's pages.
    collection: CollectionTree;
    /// Every source the sidebar can show, hidden ones included, in order.
    list: readonly SourceEntry[];
    hidden: readonly string[];
    view: SourcesView;
    layout: SidebarLayout;
    /// The source whose pages show at the start (the open one).
    initialOpen: string | null;
    /// The current track's source (playing or paused); null while there is none.
    nowSource: string | null;
    /// A listed playlist row holds the record (one record in the sidebar, SB-D6): a source
    /// with no logo lets it go; one with its logo keeps the logo coloured.
    recordHeld?: boolean;
    /// Playback is running (turns the record).
    playing?: boolean;
    /// Moves a section within `sectionRows(list, ownAt)`; the caller writes the sources' full
    /// order and the playlists' place.
    onMoveSection: (from: number, to: number) => void;
    /// OxiTide's playlists' pins and line, shown while their section is open.
    ownBody: Snippet;
  } = $props();

  const treeView = playlistView();
  const recency = playlistRecency();

  let expanded = $state<string | null>(null);
  let sourceListEl = $state<HTMLElement | null>(null);
  let pageListEl = $state<HTMLElement | null>(null);
  let announce = $state("");

  onMount(() => {
    expanded = initialOpen;
  });

  const expandedEntry = $derived(list.find((entry) => entry.key === expanded) ?? null);

  function nameOf(entry: SourceEntry): string {
    return entry.kind === "local" ? t("source.local") : entry.name;
  }

  // ---- Sections: the sources and OxiTide's playlists ----

  /// The sections in order: the sources, with the playlists at their place.
  const sections = $derived(sectionRows(list.map((entry) => entry.key), layout.prefs.ownAt));
  const byKey = $derived(new Map(list.map((entry) => [entry.key, entry])));

  /// A section's name as announcements and labels say it.
  function sectionName(key: string): string {
    if (key === OWN_SECTION) return t("nav.oxitidePlaylists");
    const entry = byKey.get(key);
    return entry ? nameOf(entry) : key;
  }

  function moved(key: string, to: number) {
    announce = t("nav.arrange.sourceMoved", { source: sectionName(key), position: to + 1, total: sections.length });
  }

  const sourceSort = createSortable({
    list: () => sourceListEl,
    onMove: (from, to) => {
      const key = sections[from];
      onMoveSection(from, to);
      moved(key, to);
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
    if (to < 0 || to >= sections.length) return;
    const key = sections[index];
    onMoveSection(index, to);
    await tick();
    moved(key, to);
    sourceListEl?.querySelector<HTMLElement>(`[data-source-row="${key}"]`)?.focus();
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

  $effect(() => () => {
    sourceSort.cancel();
    pageSort.cancel();
  });
</script>

<div class="arrange">
  <div class="pick">
    <span aria-hidden="true">{t("nav.arrange.view")}</span>
    <Segmented
      size="medium"
      value={view}
      options={[
        { value: "stacked", label: t("nav.arrange.stacked") },
        { value: "switcher", label: t("nav.arrange.switcher") },
      ]}
      label={t("nav.arrange.view")}
      onchange={(next) => layout.setView(next)}
    />
  </div>
  {#if view === "switcher"}
    <!-- What the Switcher's keys show (2026-12-18); only while the Switcher is picked. -->
    <div class="pick">
      <span aria-hidden="true">{t("nav.arrange.keys")}</span>
      <Segmented
        size="medium"
        value={layout.prefs.keys}
        options={[
          { value: "logo", label: t("nav.arrange.keysLogo") },
          { value: "name", label: t("nav.arrange.keysName") },
          { value: "both", label: t("nav.arrange.keysBoth") },
        ]}
        label={t("nav.arrange.keys")}
        onchange={(next) => layout.setKeys(next)}
      />
    </div>
  {/if}

  <ul
    class="sources"
    class:dragging={sourceSort.dragging !== null}
    class:settling={sourceSort.settling}
    bind:this={sourceListEl}
    aria-label={t("nav.sources")}
  >
    {#each sections as key, i (key)}
      {@const entry = byKey.get(key)}
      {#if key === OWN_SECTION}
        {@const isHidden = layout.prefs.ownHidden}
        {@const open = expanded === key}
        <!-- OxiTide's playlists: a section like a source's, named short ("Playlists" fits where
             "OxiTide playlists" does not); the label and tooltip say it in full. -->
        <li class="slot" data-slot class:lifted={sourceSort.dragging?.from === i} style:transform={sourceSort.transform(i)}>
          <div class="source-row" class:hidden-source={isHidden}>
            <button
              class="grab"
              data-source-row={key}
              aria-expanded={open}
              aria-label={t("nav.arrange.ownLabel", { hidden: isHidden ? "yes" : "no" })}
              aria-describedby="arrange-tip"
              title={t("nav.oxitidePlaylists")}
              onpointerdown={(event) => sourceSort.press(event, i)}
              onclick={() => toggle(key)}
              onkeydown={(event) => onSourceKey(event, i)}
            >
              <span class="section-icon"><Icon name="list-music" size={18} /></span>
              <span class="name">{t("nav.arrange.ownSection")}</span>
              <Icon name={open ? "chevron-down" : "chevron-right"} size={15} />
            </button>
            <button
              class="mini eye"
              aria-pressed={!isHidden}
              aria-label={t("nav.arrange.showSource", { source: t("nav.oxitidePlaylists") })}
              title={t("nav.arrange.showSource", { source: t("nav.oxitidePlaylists") })}
              onclick={() => layout.setOwnHidden(!isHidden)}
            >
              <Icon name={isHidden ? "eye-off" : "eye"} size={16} />
            </button>
            <span class="grip" aria-hidden="true" onpointerdown={(event) => sourceSort.press(event, i)}>
              <Icon name="grip-vertical" size={16} />
            </span>
          </div>
          {#if open}
            <div class="own-body">{@render ownBody()}</div>
          {/if}
        </li>
      {:else if entry}
      {@const isHidden = hidden.includes(entry.key)}
      {@const open = expanded === entry.key}
      {@const icon = pageCatalog(entry.kind)?.icon}
      {@const current = showsCurrent(nowSource === entry.key, !icon, recordHeld)}
      {@const status = sourceStatus(entry.state, entry.message, sources.activity(entry.key), current, playing)}
      <li class="slot" data-slot class:lifted={sourceSort.dragging?.from === i} style:transform={sourceSort.transform(i)}>
        <div class="source-row" class:hidden-source={isHidden}>
          <button
            class="grab"
            data-source-row={entry.key}
            aria-expanded={open}
            aria-label={t("nav.arrange.sourceLabel", { source: nameOf(entry), hidden: isHidden ? "yes" : "no" })}
            aria-describedby="arrange-tip"
            onpointerdown={(event) => sourceSort.press(event, i)}
            onclick={() => toggle(entry.key)}
            onkeydown={(event) => onSourceKey(event, i)}
          >
            <SourceMarker marker={status.marker} progress={status.progress} running={playing} {icon} />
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
                  <ArrangeLine
                    lifted={pageSort.dragging?.from === j}
                    data-page-row={row}
                    aria-describedby="arrange-tip"
                    onpointerdown={(event) => pageSort.press(event, j)}
                    onkeydown={(event) => onPageKey(event, j)}
                  />
                {:else}
                  {@const page = catalog.pages[row]}
                  <button
                    class="page-row"
                    class:below={j > lineIndex}
                    data-page-row={row}
                    aria-label={t("nav.collection.rowLabel", { item: page.label, state: j < lineIndex ? "shown" : "hidden" })}
                    aria-describedby="arrange-tip"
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
          {#if entry.kind === "tidal" && !collection.error}
            <!-- TIDAL's playlist tree: only its line moves, with the pages' gesture (SB-D11). -->
            <p class="tree-head">{t("route.playlists")}</p>
            <TreeLineArrange
              entries={shownEntries(collection.root, treeView.prefs, (uuid) => recency.rank(uuid))}
              split={layout.tree(entry.key).split}
              label={t("nav.sourcePlaylists", { source: nameOf(entry) })}
              describedBy="arrange-tip"
              onSplit={(split) => layout.setTreeSplit(entry.key, split)}
            />
          {/if}
        {/if}
      </li>
      {/if}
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
  /* A pick (Show sources, Keys show; 2026-12-18, owner): a 2px accent rule on its left (the
     bar's colour, Arrange's), the label above, the choice control under it. */
  .pick {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    margin: 10px 2px 0 9px;
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
  }
  .pick::before {
    content: "";
    position: absolute;
    top: 1px;
    bottom: 1px;
    left: -9px;
    width: 2px;
    border-radius: 1px;
    background: var(--accent);
  }
  .pick > span {
    line-height: 1.2;
    white-space: nowrap;
  }
  .pick + .sources {
    margin-top: 12px;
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

  /* A section (a source, or OxiTide's playlists): a raised key with its marker slot, name, eye
     and grip (2026-12-17: something you pick up and move is raised). Lifted, it adds the panel
     shadow and a 35% accent ring. */
  .source-row {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 36px;
    padding-right: 4px;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background: var(--surface-raised);
    box-shadow: var(--shadow-raised);
    color: var(--text);
  }
  .source-row.hidden-source .grab,
  .source-row.hidden-source .grip {
    opacity: 0.55;
  }
  .slot.lifted > .source-row {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--surface-raised);
    box-shadow:
      var(--shadow-raised),
      inset 0 0 0 1px color-mix(in srgb, var(--accent) 35%, transparent),
      var(--shadow-panel);
  }
  /* The playlists' icon, in the marker slot's 20px box, so its name lines up with the sources'. */
  .section-icon {
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
    color: var(--text-muted);
  }
  .own-body {
    margin: 4px 0 2px 8px;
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
  /* The tree's heading inside Arrange: the at-rest playlist heading's type, indented with the
     pages. */
  .tree-head {
    margin: 8px 0 0 17px;
    color: var(--text-muted);
    font-size: 12px;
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
