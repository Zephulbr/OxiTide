<script lang="ts">
  import { tick } from "svelte";
  import { flip } from "svelte/animate";
  import { cubicOut } from "svelte/easing";
  import { prefetchIntent } from "../viewData";
  import { appearance } from "../appearance.svelte";
  import type { CollectionActions } from "../collectionActions.svelte";
  import type { CollectionTree } from "../collection.svelte";
  import { dropZone, type DropZone } from "../dragDrop.svelte";
  import { createHoverIntent } from "../hoverIntent.svelte";
  import { t } from "../i18n.svelte";
  import { openLocalSetup } from "../localLibrary";
  import { menu, menuFor, type MenuItem } from "../menu.svelte";
  import type { Nav } from "../nav.svelte";
  import type { PlaylistActions } from "../playlists.svelte";
  import { playlistView } from "../playlistView.svelte";
  import { playlistViewMenuItems } from "../playlistViewMenu";
  import { portal } from "../portal";
  import { morePages, shownPages, type SidebarLayout, type SourcesView } from "../sidebarLayout.svelte";
  import { pageActive, pageCatalog, type SidebarPage } from "../sidebarPages";
  import { sources, type SourceEntry } from "../sources.svelte";
  import { sourceStatus, type SourceStatus } from "../sourceStatus";
  import { tagHealth } from "../tagHealth.svelte";
  import Icon from "./Icon.svelte";
  import PlaylistTree from "./PlaylistTree.svelte";
  import SourceLamp from "./SourceLamp.svelte";

  /// The sidebar's sources block (spec 2026-12-09 sidebar sources): one ordered list of
  /// sources with exactly one open, shown Stacked (each source a row, the open one's pages
  /// under it) or as a Switcher (the sources as keys in a row, the open one's pages under the
  /// row). Both fold to the same rail column, where pointing at a source opens a flyout of its
  /// pages. The order, visibility and pages come from the caller and `layout`.
  let {
    nav,
    rail,
    hoverFlyouts,
    view,
    list,
    openKey,
    onOpen,
    onArrange,
    nowSource,
    playing,
    collection,
    playlistActions,
    actions,
    layout,
  }: {
    nav: Nav;
    /// Collapsed to the icon rail (and not peeking open).
    rail: boolean;
    /// Pointing at a rail source opens its flyout. Off while hovering the rail opens the whole
    /// sidebar (`ui.hover_panels`); a click still opens it.
    hoverFlyouts: boolean;
    view: SourcesView;
    /// The sources the sidebar shows, in order.
    list: readonly SourceEntry[];
    openKey: string | null;
    onOpen: (key: string) => void;
    onArrange: () => void;
    /// The source of the track playing now; null while nothing plays.
    nowSource: string | null;
    /// Playback is running (spins the playing playlist's mark).
    playing: boolean;
    collection: CollectionTree;
    playlistActions: PlaylistActions;
    actions: CollectionActions;
    layout: SidebarLayout;
  } = $props();

  const openEntry = $derived(list.find((entry) => entry.key === openKey) ?? null);
  /// Source names glide to a new order (`--dur-state`); none in Studio or under reduced motion.
  const glide = $derived(appearance.navMotion ? 180 : 0);

  /// An opened source's pages fade and rise in (transform and opacity only, DESIGN §2.3). A
  /// local transition, so pages already open when the sidebar mounts do not play it.
  function rise(_node: Element) {
    if (!appearance.navMotion) return { duration: 0 };
    return {
      duration: 180,
      easing: cubicOut,
      css: (progress: number) => `opacity: ${progress}; transform: translateY(${(1 - progress) * -6}px)`,
    };
  }

  function nameOf(entry: SourceEntry): string {
    return entry.kind === "local" ? t("source.local") : entry.name;
  }

  /// Reads the source's activity, so only the expressions that show it re-run on a scan's ticks.
  function statusOf(entry: SourceEntry): SourceStatus {
    return sourceStatus(entry.state, entry.message, sources.activity(entry.key), nowSource === entry.key);
  }

  /// The source's accessible name: its name, and its state when it is not at rest.
  function labelOf(entry: SourceEntry, status: SourceStatus): string {
    return status.lamp === "off" ? nameOf(entry) : t("nav.sourceWithStatus", { source: nameOf(entry), status: status.label });
  }

  /// A dragged track resting on a closed source's name opens it, so its playlists can take the
  /// drop (SB-D5). Its zone gives no verdict: the drop itself goes to a playlist.
  const SPRING_MS = 600;
  function springZone(key: string, open: boolean): DropZone {
    return open ? { key: `source:${key}` } : { key: `source:${key}`, spring: { ms: SPRING_MS, open: () => onOpen(key) } };
  }

  function sourceMenu(): MenuItem[] {
    return [{ id: "arrange-sidebar", label: t("nav.arrange.title"), icon: "pencil", run: onArrange }];
  }

  // ---- TIDAL's playlist tree header ----

  const playlistViewPrefs = playlistView();

  function showAtButton(event: MouseEvent, items: MenuItem[]) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    menu.show(rect.left, rect.bottom + 4, items, event.currentTarget as HTMLElement);
  }

  function openViewMenu(event: MouseEvent) {
    showAtButton(
      event,
      playlistViewMenuItems(playlistViewPrefs.prefs, {
        setSort: (key) => playlistViewPrefs.setSort(key),
        setFilter: (filter) => playlistViewPrefs.setFilter(filter),
      }),
    );
  }

  function openCreateMenu(event: MouseEvent) {
    showAtButton(event, [
      { id: "new-playlist", label: t("nav.newPlaylist"), icon: "list-plus", run: () => playlistActions.openCreate() },
      { id: "new-folder", label: t("nav.newFolder"), icon: "folder-plus", run: () => actions.openCreateFolder("root") },
    ]);
  }

  // ---- Switcher keys: a tab list, the arrows move between the keys ----

  async function onKeysKey(event: KeyboardEvent) {
    const keys = list.map((entry) => entry.key);
    const at = keys.indexOf(openKey ?? "");
    let next = -1;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (at + 1) % keys.length;
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (at - 1 + keys.length) % keys.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = keys.length - 1;
    if (next < 0 || keys.length === 0) return;
    event.preventDefault();
    onOpen(keys[next]);
    await tick();
    document.getElementById(`source-tab-${keys[next]}`)?.focus();
  }

  // ---- The rail: a flyout of the pointed source's pages ----

  const flyIntent = createHoverIntent({ isHeld: () => menu.open !== null });
  let flyWanted = $state<string | null>(null);
  const flyKey = $derived(rail && flyIntent.open ? flyWanted : null);
  const flyEntry = $derived(flyKey === null ? null : (list.find((entry) => entry.key === flyKey) ?? null));
  let flyEl = $state<HTMLElement | null>(null);
  let flyAt = $state<{ left: number; top: number }>({ left: 0, top: 0 });
  const railButtons = $state<Record<string, HTMLButtonElement | null>>({});

  $effect(() => {
    if (!rail) flyIntent.reset();
  });

  function place(key: string) {
    const rect = railButtons[key]?.getBoundingClientRect();
    if (rect) flyAt = { left: rect.right + 6, top: rect.top - 6 };
  }

  function pointAt(key: string) {
    if (!hoverFlyouts) return;
    flyWanted = key;
    place(key);
    // Moving between sources while one is open switches at once.
    flyIntent.enter(flyIntent.open);
  }

  async function railClick(event: MouseEvent, key: string) {
    onOpen(key);
    flyWanted = key;
    place(key);
    flyIntent.enter(true);
    // From the keyboard, the flyout takes the focus.
    if (event.detail === 0) {
      await tick();
      flyEl?.querySelector<HTMLElement>("[role='menuitem']")?.focus();
    }
  }

  function closeFly(refocus: boolean) {
    const key = flyKey;
    flyIntent.reset();
    if (refocus && key) railButtons[key]?.focus();
  }

  /// Keeps the flyout inside the window once its height is known.
  $effect(() => {
    if (!flyEl) return;
    const height = flyEl.offsetHeight;
    const max = window.innerHeight - height - 8;
    if (flyAt.top > max) flyAt = { ...flyAt, top: Math.max(8, max) };
  });

  function onFlyKey(event: KeyboardEvent) {
    const items = [...(flyEl?.querySelectorAll<HTMLElement>("[role='menuitem']") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeFly(true);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      items[event.key === "Home" ? 0 : items.length - 1]?.focus();
    } else if (event.key === "Tab") {
      closeFly(false);
    }
  }

  function onFlyFocusOut(event: FocusEvent) {
    const next = event.relatedTarget as Node | null;
    if (next && (flyEl?.contains(next) || Object.values(railButtons).some((b) => b?.contains(next)))) return;
    if (next) flyIntent.reset();
  }

  function goFromFly(page: SidebarPage) {
    nav.goto(page.route);
    closeFly(true);
  }
</script>

{#snippet pageButton(page: SidebarPage, inFlyout = false)}
  {@const active = pageActive(page, nav.route)}
  {@const count = page.key === "local-tag-health" ? tagHealth.count : 0}
  {@const named = count > 0 ? t("nav.tagHealthCount", { label: page.label, count }) : page.label}
  {#if inFlyout}
    <button
      class="nav-item fly-item"
      class:active
      role="menuitem"
      tabindex="-1"
      aria-current={active ? "page" : undefined}
      onclick={() => goFromFly(page)}
      use:prefetchIntent={page.route}
      aria-label={named}
    >
      <Icon name={page.icon} size={18} /><span class="label">{page.label}</span>
      {#if count > 0}<span class="nav-count tnum">{count}</span>{/if}
    </button>
  {:else}
    <button
      class="nav-item"
      class:active
      aria-current={active ? "page" : undefined}
      onclick={() => nav.goto(page.route)}
      use:prefetchIntent={page.route}
      title={named}
      aria-label={named}
    >
      <Icon name={page.icon} /><span class="label">{page.label}</span>
      {#if count > 0}<span class="nav-count tnum">{count}</span>{/if}
    </button>
  {/if}
{/snippet}

{#snippet pages(entry: SourceEntry)}
  {@const catalog = pageCatalog(entry.kind)}
  {@const arrangement = layout.pages(entry.key, entry.kind)}
  {#if catalog}
    {#if entry.kind === "local" && entry.state === "needs_setup"}
      <button class="nav-item" onclick={() => openLocalSetup(nav)} title={t("nav.local.setUp")} aria-label={t("nav.local.setUp")}>
        <Icon name="hard-drive" /><span class="label">{t("nav.local.setUp")}</span>
      </button>
    {:else}
      {#each shownPages(arrangement) as key (key)}
        {@render pageButton(catalog.pages[key])}
      {/each}
      {#if morePages(arrangement).length > 0}
        <button
          class="more"
          onclick={() => layout.setMore(entry.key, entry.kind, !arrangement.more)}
          aria-expanded={arrangement.more}
        >
          <span>{arrangement.more ? t("nav.showLess") : t("nav.showMore")}</span>
          <Icon name={arrangement.more ? "chevron-up" : "chevron-down"} size={16} />
        </button>
        {#if arrangement.more}
          {#each morePages(arrangement) as key (key)}
            {@render pageButton(catalog.pages[key])}
          {/each}
        {/if}
      {/if}
    {/if}
  {/if}
  {#if entry.kind === "tidal"}
    <!-- TIDAL's own playlists stay in TIDAL's section (V2-D11). -->
    <div class="playlist-head">
      <span class="playlist-title">{t("route.playlists")}</span>
      <button class="mini" onclick={openCreateMenu} title={t("nav.newPlaylistOrFolder")} aria-label={t("nav.newPlaylistOrFolder")}>
        <Icon name="plus" size={16} />
      </button>
      <button class="mini" onclick={openViewMenu} title={t("nav.playlistView")} aria-label={t("nav.playlistViewLabel")}>
        <Icon name="sliders-horizontal" size={16} />
      </button>
    </div>
    <div class="tree">
      {#if collection.error}
        <p class="muted tree-error">{collection.error}</p>
      {:else}
        <PlaylistTree entries={collection.root} {collection} {nav} {actions} rail={false} {playing} {playlistActions} />
      {/if}
    </div>
  {/if}
{/snippet}

{#if rail}
  <div class="rail-sources">
    {#each list as entry (entry.key)}
      {@const status = statusOf(entry)}
      <button
        class="rail-source"
        class:open={entry.key === openKey}
        bind:this={railButtons[entry.key]}
        aria-haspopup="menu"
        aria-expanded={flyKey === entry.key}
        aria-label={labelOf(entry, status)}
        title={nameOf(entry)}
        onclick={(event) => railClick(event, entry.key)}
        onpointerenter={() => pointAt(entry.key)}
        onpointerleave={() => flyIntent.leave()}
      >
        <SourceLamp tone={entry.kind} lamp={status.lamp} progress={status.progress} />
        <span class="rail-name">{nameOf(entry)}</span>
      </button>
    {/each}
  </div>
  {#if flyEntry}
    {@const catalog = pageCatalog(flyEntry.kind)}
    {@const arrangement = layout.pages(flyEntry.key, flyEntry.kind)}
    {@const status = statusOf(flyEntry)}
    <div
      class="source-flyout"
      bind:this={flyEl}
      use:portal
      role="menu"
      tabindex="-1"
      aria-label={t("nav.sourcePages", { source: nameOf(flyEntry) })}
      style:left="{flyAt.left}px"
      style:top="{flyAt.top}px"
      onpointerenter={() => flyIntent.enter(true)}
      onpointerleave={() => flyIntent.leave()}
      onkeydown={onFlyKey}
      onfocusout={onFlyFocusOut}
    >
      <div class="fly-head" aria-hidden="true">
        <SourceLamp tone={flyEntry.kind} lamp={status.lamp} progress={status.progress} />
        <span class="source-name">{nameOf(flyEntry)}</span>
        {#if status.text}<span class="status">{status.text}</span>{/if}
      </div>
      {#if flyEntry.kind === "local" && flyEntry.state === "needs_setup"}
        <button class="nav-item fly-item" role="menuitem" tabindex="-1" onclick={() => { openLocalSetup(nav); closeFly(true); }}>
          <Icon name="hard-drive" size={18} /><span class="label">{t("nav.local.setUp")}</span>
        </button>
      {:else if catalog}
        {#each shownPages(arrangement) as key (key)}
          {@render pageButton(catalog.pages[key], true)}
        {/each}
        {#if morePages(arrangement).length > 0 && shownPages(arrangement).length > 0}
          <div class="fly-rule" role="separator"></div>
        {/if}
        {#each morePages(arrangement) as key (key)}
          {@render pageButton(catalog.pages[key], true)}
        {/each}
      {/if}
    </div>
  {/if}
{:else if view === "switcher"}
  {#if list.length > 0}
    <!-- svelte-ignore a11y_interactive_supports_focus -->
    <div class="keys" role="tablist" aria-label={t("nav.sources")} tabindex="-1" onkeydown={onKeysKey}>
      {#each list as entry (entry.key)}
        {@const open = entry.key === openKey}
        {@const status = statusOf(entry)}
        <button
          class="key"
          class:open
          id="source-tab-{entry.key}"
          role="tab"
          aria-selected={open}
          aria-controls={open ? "source-panel" : undefined}
          tabindex={open ? 0 : -1}
          aria-label={labelOf(entry, status)}
          title={nameOf(entry)}
          onclick={() => onOpen(entry.key)}
          use:dropZone={springZone(entry.key, open)}
          use:menuFor={sourceMenu}
          animate:flip={{ duration: glide }}
        >
          <SourceLamp tone={entry.kind} lamp={status.lamp} progress={status.progress} />
          <span class="key-name">{nameOf(entry)}</span>
        </button>
      {/each}
    </div>
    {#if openEntry}
      {@const status = statusOf(openEntry)}
      {#if status.text}<p class="key-status" title={openEntry.message}>{status.text}</p>{/if}
      {#key openEntry.key}
        <div
          class="source-pages"
          id="source-panel"
          role="tabpanel"
          aria-labelledby="source-tab-{openEntry.key}"
          in:rise
        >
          {@render pages(openEntry)}
        </div>
      {/key}
    {/if}
  {/if}
{:else}
  {#each list as entry (entry.key)}
    {@const open = entry.key === openKey}
    {@const status = statusOf(entry)}
    <div class="source" animate:flip={{ duration: glide }}>
      <button
        class="source-head"
        class:open
        aria-expanded={open}
        aria-controls={open ? `source-pages-${entry.key}` : undefined}
        aria-label={labelOf(entry, status)}
        onclick={() => onOpen(entry.key)}
        use:dropZone={springZone(entry.key, open)}
        use:menuFor={sourceMenu}
      >
        <SourceLamp tone={entry.kind} lamp={status.lamp} progress={status.progress} />
        <span class="source-name">{nameOf(entry)}</span>
        {#if status.text}<span class="status" title={entry.message}>{status.text}</span>{/if}
      </button>
      {#if open}
        <div
          class="source-pages"
          id="source-pages-{entry.key}"
          role="group"
          aria-label={nameOf(entry)}
          in:rise
        >
          {@render pages(entry)}
        </div>
      {/if}
    </div>
  {/each}
{/if}

<style>
  /* Nav items: the sidebar's own recipe (Sidebar.svelte), repeated for the pages here. */
  .nav-item {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    padding: 8px 9px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
  }
  .nav-item :global(svg) {
    flex: none;
    width: 20px;
    height: 20px;
  }
  .nav-item:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .nav-item.active {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  @media (forced-colors: active) {
    .nav-item.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nav-count {
    flex: none;
    margin-left: auto;
    font-size: 12px;
    opacity: 0.8;
  }

  /* A source's name: small caps, the open one at full strength. Its state, when it has one to
     say, sits at the row's end. */
  .source {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .source-head {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    padding: 8px 9px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
  }
  .source-head:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .source-head.open {
    color: var(--text);
  }
  .source-head.open:hover {
    background: none;
  }
  .source-name,
  .key-name,
  .rail-name {
    font-size: 11.5px;
    font-weight: 800;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    white-space: nowrap;
  }
  .source-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .status {
    flex: none;
    max-width: 55%;
    overflow: hidden;
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .source-pages {
    display: flex;
    flex-direction: column;
    gap: 2px;
    /* A little air below an open source, before the next source's name. */
    padding-bottom: 6px;
  }

  /* Show more / Show less under a source's shown pages. */
  .more {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    padding: 6px 9px 6px 40px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 500;
    text-align: left;
  }
  .more:hover {
    color: var(--text);
  }

  /* Switcher: the sources as keys in a row (they wrap to a second row when they do not fit,
     SB-D3). The open key is pressed in. */
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: 3px;
    margin-bottom: 4px;
  }
  .key {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    min-width: max-content;
    padding: 7px 8px 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    line-height: 1;
  }
  .key .key-name {
    font-size: 10.5px;
    letter-spacing: 0.1em;
  }
  .key:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .key.open,
  .rail-source.open {
    background: color-mix(in srgb, var(--text) 6%, transparent);
    box-shadow: inset 0 0 0 1px var(--line);
    color: var(--text);
  }
  @media (forced-colors: active) {
    .key.open,
    .rail-source.open {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  .key-status {
    margin: 0 9px 4px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  /* TIDAL's playlist tree header, as it was under My Collection. */
  .playlist-head {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 8px 9px 3px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .playlist-title {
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
  .tree {
    flex-shrink: 0;
  }
  .tree-error {
    padding: 0 9px;
    font-size: 12.5px;
  }

  /* The rail: each source is its lamp with its name under it. */
  .rail-sources {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }
  .rail-source {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    width: 100%;
    padding: 7px 0 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    line-height: 1;
  }
  .rail-source:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .rail-name {
    max-width: 100%;
    overflow: hidden;
    font-size: 9px;
    letter-spacing: 0.06em;
    text-overflow: ellipsis;
  }
  /* The flyout beside the rail: the menu surface, its source's name on top. */
  .source-flyout {
    position: fixed;
    z-index: 40;
    display: flex;
    flex-direction: column;
    gap: 1px;
    width: 200px;
    padding: 4px 6px 6px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-float);
    backdrop-filter: blur(var(--glass-blur));
    box-shadow: var(--shadow-panel);
    font-size: calc(var(--font-body-size) + 1px);
  }
  .fly-head {
    display: flex;
    align-items: center;
    gap: 9px;
    margin-bottom: 3px;
    padding: 7px 8px;
    border-bottom: 1px solid var(--line);
    color: var(--text);
  }
  .fly-item {
    gap: 10px;
    padding: 6px 8px;
  }
  .fly-item :global(svg) {
    width: 18px;
    height: 18px;
  }
  .fly-rule {
    height: 1px;
    margin: 4px 6px;
    background: var(--line);
  }
</style>
