<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import { prefetchIntent } from "../viewData";
  import { appearance } from "../appearance.svelte";
  import type { CollectionActions } from "../collectionActions.svelte";
  import type { CollectionTree } from "../collection.svelte";
  import { dragDrop, dropZone, type DropZone } from "../dragDrop.svelte";
  import { createHoverIntent } from "../hoverIntent.svelte";
  import { t } from "../i18n.svelte";
  import { openLocalSetup } from "../localLibrary";
  import { menu, menuFor, type MenuItem } from "../menu.svelte";
  import type { Nav } from "../nav.svelte";
  import { createNavGlide, plateAt, slidePlate, type GlideSnapshot } from "../navMotion";
  import type { PlaylistActions } from "../playlists.svelte";
  import { playlistRecency } from "../playlistRecency.svelte";
  import { entryHolds, shownEntries } from "../playlistSort";
  import { playlistView } from "../playlistView.svelte";
  import { playlistViewMenuItems } from "../playlistViewMenu";
  import { playSource } from "../playSource.svelte";
  import { portal } from "../portal";
  import { lineRows, morePages, shownPages, type SidebarLayout, type SourcesView } from "../sidebarLayout.svelte";
  import { pageActive, pageCatalog, type SidebarPage } from "../sidebarPages";
  import { sources, type SourceEntry } from "../sources.svelte";
  import { showsCurrent, sourceStatus, type SourceStatus } from "../sourceStatus";
  import { tagHealth } from "../tagHealth.svelte";
  import Icon from "./Icon.svelte";
  import PlaylistTree from "./PlaylistTree.svelte";
  import SourceMarker from "./SourceMarker.svelte";

  /// The sidebar's sources block (spec 2026-12-09 sidebar sources): one ordered list of
  /// sources, shown Stacked (each source a row that expands to its pages on its own) or as a
  /// Switcher (the sources as keys in a recessed track, the selected one on a raised plate, its
  /// pages under the track). Both fold to the rail, a column of small keys,
  /// where pointing at a source opens a flyout of its pages. The order, visibility and pages
  /// come from the caller and `layout`.
  let {
    nav,
    rail,
    hoverFlyouts,
    view,
    list,
    openKey,
    expanded,
    onOpen,
    onSpring,
    onArrange,
    nowSource,
    recordHeld = false,
    playing,
    collection,
    playlistActions,
    actions,
    layout,
    scroller = null,
    ghosts = null,
    own,
    ownAt = 0,
  }: {
    /// OxiTide's playlists' section (2026-12-17), drawn with a rule toward each source beside it
    /// (`above`, `below`); none while their eye hides them. Stacked shows it at `ownAt` among the
    /// sources, gliding with them; the Switcher and the rail take the first source's place, so it
    /// shows above them at 0 and under them otherwise (the place is kept for Stacked).
    own?: Snippet<[boolean, boolean]>;
    /// How many of `list` come before the playlists.
    ownAt?: number;
    nav: Nav;
    /// Collapsed to the icon rail (and not peeking open).
    rail: boolean;
    /// Pointing at a rail source opens its flyout. Off while hovering the rail opens the whole
    /// sidebar (`ui.hover_panels`); a click still opens it.
    hoverFlyouts: boolean;
    view: SourcesView;
    /// The sources the sidebar shows, in order.
    list: readonly SourceEntry[];
    /// The selected source: the Switcher's and the rail's plate.
    openKey: string | null;
    /// Stacked: the sources shown expanded, each toggled on its own.
    expanded: readonly string[];
    /// A click on a source's name or key (Stacked toggles it; the others select it).
    onOpen: (key: string) => void;
    /// A drag rested on a closed source: open it.
    onSpring: (key: string) => void;
    onArrange: () => void;
    /// The current track's source (playing or paused); null while there is none.
    nowSource: string | null;
    /// A listed playlist row holds the record (one record in the sidebar, SB-D6): a source
    /// shown with the record lets it go; one shown with its logo keeps the logo coloured.
    recordHeld?: boolean;
    /// Playback is running (turns the records).
    playing: boolean;
    collection: CollectionTree;
    playlistActions: PlaylistActions;
    actions: CollectionActions;
    layout: SidebarLayout;
    /// The sidebar's scroll area, which an opened source's name keeps its place in.
    scroller?: HTMLElement | null;
    /// The overlay above the scroll area where the pages that left fade out.
    ghosts?: HTMLElement | null;
  } = $props();

  const openEntry = $derived(list.find((entry) => entry.key === openKey) ?? null);

  // ---- Tag health's to-do (SB-D12) ----

  const TAG_HEALTH = "local-tag-health";
  /// Tag health's issue count as the sidebar shows it: none while the user hid it.
  const issues = $derived(layout.prefs.issueCount ? tagHealth.count : 0);

  function issueMenuItems(): MenuItem[] {
    const shown = layout.prefs.issueCount;
    return [
      {
        id: "issue-count",
        label: shown ? t("nav.tagHealth.hideCount") : t("nav.tagHealth.showCount"),
        icon: shown ? "eye-off" : "eye",
        run: () => layout.setIssueCount(!shown),
      },
    ];
  }

  /// Right-clicking Tag health hides or shows its count; other pages keep no menu.
  function issueMenu(node: HTMLElement, page: SidebarPage) {
    return page.key === TAG_HEALTH ? menuFor(node, issueMenuItems) : undefined;
  }

  function nameOf(entry: SourceEntry): string {
    return entry.kind === "local" ? t("source.local") : entry.name;
  }

  function iconOf(entry: SourceEntry) {
    return pageCatalog(entry.kind)?.icon;
  }

  /// Reads the source's activity, so only the expressions that show it re-run on a scan's ticks.
  /// `drawsRecord`: the view shows playing as the record (a source without a logo, outside the
  /// Switcher), which a listed playlist row then holds instead.
  function statusOf(entry: SourceEntry, drawsRecord = !iconOf(entry)): SourceStatus {
    const current = showsCurrent(nowSource === entry.key, drawsRecord, recordHeld);
    return sourceStatus(entry.state, entry.message, sources.activity(entry.key), current, playing);
  }

  /// The source's accessible name: its name, and its state when it has one to say.
  function labelOf(entry: SourceEntry, status: SourceStatus): string {
    return status.marker === "none" && status.text === null
      ? nameOf(entry)
      : t("nav.sourceWithStatus", { source: nameOf(entry), status: status.label });
  }

  /// A dragged track resting on a closed source's name opens it, so its playlists can take the
  /// drop (SB-D5). Its zone gives no verdict: the drop itself goes to a playlist. While the
  /// dwell runs the name shows the drop ring, and (with motion) a fill sweeps across it.
  const SPRING_MS = 600;
  function springZone(key: string, open: boolean): DropZone {
    return open ? { key: `source:${key}` } : { key: `source:${key}`, spring: { ms: SPRING_MS, open: () => onSpring(key) } };
  }
  function arming(key: string): boolean {
    return dragDrop.springing === `source:${key}`;
  }

  // ---- Motion: opening a source (DESIGN §2.17; transform and opacity only) ----

  let root = $state<HTMLElement | null>(null);
  /// The Switcher's or the rail's track, whose plate slides to the opened key.
  let track = $state<HTMLElement | null>(null);
  const glider = createNavGlide();
  /// The pages blocks the layout shows: the expanded sources' in Stacked, the selected one's
  /// in the Switcher, none in the rail.
  const pagesKeys = $derived(rail ? [] : view === "stacked" ? expanded : openKey === null ? [] : [openKey]);
  const change = $derived(`${openKey}|${pagesKeys.join(",")}|${list.map((entry) => entry.key).join(",")}`);
  const shape = $derived(`${view}|${rail}`);
  /// The layout the DOM shows now (view and rail), so a change of it is shown without motion.
  let shownShape: string | null = null;
  /// The source whose name was clicked last: it keeps its place on screen while the rest glides.
  let clicked: string | null = null;
  let taken: { shape: string | null; glide: GlideSnapshot; pagesKeys: string[]; plate: DOMRect | null } | null = null;

  function blocks(): Map<string, HTMLElement> {
    const found = new Map<string, HTMLElement>();
    for (const element of root?.querySelectorAll<HTMLElement>("[data-source-key]") ?? []) {
      found.set(element.dataset.sourceKey ?? "", element);
    }
    return found;
  }

  function pagesShown(): HTMLElement[] {
    return [...(root?.querySelectorAll<HTMLElement>("[data-pages-key]") ?? [])];
  }

  function toggleSource(key: string) {
    clicked = key;
    onOpen(key);
  }

  // Before the DOM changes: where the names are, where the plate is, and a copy of the pages
  // about to close.
  $effect.pre(() => {
    void change;
    void shape;
    const next = pagesKeys;
    untrack(() => {
      if (!root || !scroller) return;
      const pages = pagesShown();
      const leaving = pages.filter((element) => !next.includes(element.dataset.pagesKey ?? ""));
      taken = {
        shape: shownShape,
        glide: glider.capture({ scroller, items: blocks() }, leaving),
        pagesKeys: pages.map((element) => element.dataset.pagesKey ?? ""),
        plate: plateAt(track),
      };
    });
  });

  // After it: the clicked name holds its place, what stayed glides, the old pages fade where
  // they were, the new ones fade in, and the plate slides. A change of view or of the rail
  // simply shows the new layout.
  $effect(() => {
    void change;
    const now = shape;
    untrack(() => {
      const before = taken;
      const anchor = clicked;
      taken = null;
      clicked = null;
      shownShape = now;
      if (!before || !root || !scroller || before.shape !== now) return;
      const entering = pagesShown().filter((element) => !before.pagesKeys.includes(element.dataset.pagesKey ?? ""));
      glider.play(before.glide, {
        scroller,
        items: blocks(),
        anchor: view === "stacked" && !rail ? (anchor ?? openKey) : null,
        layer: ghosts,
        entering,
        motion: appearance.navMotion,
      });
      slidePlate(track, before.plate, appearance.navMotion);
    });
  });

  function sourceMenu(): MenuItem[] {
    return [{ id: "arrange-sidebar", label: t("nav.arrange.title"), icon: "pencil", run: onArrange }];
  }

  // ---- TIDAL's playlist tree header ----

  const playlistViewPrefs = playlistView();
  const recency = playlistRecency();

  /// A source's playlist tree cut by its line (SB-D11): its top-level entries as sorted and
  /// filtered (a folder counts as one), the first `split` shown. The playlist played from, the
  /// one open, or the top-level folder holding either (among the folders loaded), and the folder
  /// open as the page stay listed past the line, so SB-D6's row still holds the record.
  function treeLine(key: string) {
    const top = shownEntries(collection.root, playlistViewPrefs.prefs, (uuid) => recency.rank(uuid));
    const route = nav.route;
    const held = [playSource.playlistId, route.name === "playlist" ? route.id : null].filter((id) => id !== null);
    const openFolder = route.name === "folder" ? route.id : null;
    const tree = layout.tree(key);
    return lineRows(
      top,
      tree.split,
      tree.more,
      (entry) => (entry.kind === "folder" && entry.id === openFolder) || held.some((id) => entryHolds(collection, entry, id)),
    );
  }

  /// A dragged track resting on the tree's Show more opens it, as on a closed source (SB-D5).
  function treeMoreZone(key: string, more: boolean): DropZone {
    const zone = `tree-more:${key}`;
    return more ? { key: zone } : { key: zone, spring: { ms: SPRING_MS, open: () => layout.setTreeMore(key, true) } };
  }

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
  {@const count = page.key === TAG_HEALTH ? issues : 0}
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
      use:issueMenu={page}
      aria-label={named}
    >
      <Icon name={page.icon} size={18} /><span class="label">{page.label}</span>
      {#if count > 0}<span class="todo tnum">{count}</span>{/if}
    </button>
  {:else}
    <button
      class="nav-item pilled"
      class:active
      aria-current={active ? "page" : undefined}
      onclick={() => nav.goto(page.route)}
      use:prefetchIntent={page.route}
      use:issueMenu={page}
      title={named}
      aria-label={named}
    >
      {#if active}<span class="pill" data-pill aria-hidden="true"></span>{/if}
      <Icon name={page.icon} /><span class="label">{page.label}</span>
      {#if count > 0}<span class="todo tnum">{count}</span>{/if}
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
        <!-- Tag health's to-do moves onto the Show more that hides it. -->
        {@const held = !arrangement.more && morePages(arrangement).includes(TAG_HEALTH) ? issues : 0}
        <button
          class="more"
          onclick={() => layout.setMore(entry.key, entry.kind, !arrangement.more)}
          aria-expanded={arrangement.more}
          aria-label={held > 0 ? t("nav.showMoreIssues", { label: catalog.pages[TAG_HEALTH].label, count: held }) : undefined}
        >
          <span class="more-label">{arrangement.more ? t("nav.showLess") : t("nav.showMore")}</span>
          {#if held > 0}<span class="todo tnum">{held}</span>{/if}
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
      <span class="playlist-title" id="source-playlists-{entry.key}">{t("route.playlists")}</span>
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
        {@const line = treeLine(entry.key)}
        {@const more = layout.tree(entry.key).more}
        <PlaylistTree entries={line.rows} {collection} {nav} {actions} rail={false} {playing} {playlistActions} />
        {#if line.hasMore && (more || line.hidden > 0)}
          <!-- The count is a size (SB-D12): how many top-level entries Show more holds. -->
          <button
            class="more"
            class:arming={dragDrop.springing === `tree-more:${entry.key}`}
            aria-expanded={more}
            aria-label={more ? undefined : t("nav.tree.showMore", { count: line.hidden })}
            aria-describedby="source-playlists-{entry.key}"
            onclick={() => layout.setTreeMore(entry.key, !more)}
            use:dropZone={treeMoreZone(entry.key, more)}
          >
            <span class="more-label">{more ? t("nav.showLess") : t("nav.showMore")}</span>
            {#if !more}<span class="more-count tnum" aria-hidden="true">{line.hidden}</span>{/if}
            <Icon name={more ? "chevron-up" : "chevron-down"} size={16} />
          </button>
        {/if}
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet keyBadge(status: SourceStatus)}
  <!-- The work ring or a dot, just after what the key shows; playing colours it instead. -->
  <span class="key-badge">
    <SourceMarker marker={status.marker === "playing" ? "none" : status.marker} progress={status.progress} small />
  </span>
{/snippet}

{#snippet keyFace(entry: SourceEntry, open: boolean, status: SourceStatus)}
  <!-- A key shows its source's logo, its name, or the name resting on the logo (2026-12-18,
       Arrange's "Keys show"); a source with no logo shows its name. Playing colours what it
       shows (the logo where there is one); no record, no push. -->
  {@const icon = iconOf(entry)}
  {@const shows = icon ? layout.prefs.keys : "name"}
  <!-- The plate sits under the open key and slides to the next one opened. -->
  {#if open}<span class="plate" data-plate aria-hidden="true"></span>{/if}
  <span class="key-face" class:playing={status.marker === "playing"} data-shows={shows}>
    {#if shows !== "logo"}
      <span class="key-word"
        ><span class="key-name">{nameOf(entry)}</span>{#if shows === "name"}{@render keyBadge(status)}{/if}</span
      >
    {/if}
    {#if icon && shows !== "name"}
      <span class="key-logo" aria-hidden="true"
        ><Icon name={icon} size={shows === "both" ? 20 : 22} />{@render keyBadge(status)}</span
      >
    {/if}
  </span>
{/snippet}

{#snippet railFace(entry: SourceEntry, open: boolean, status: SourceStatus)}
  <!-- A rail key shows its source's logo (2026-12-17): the logo is all that names the source
       here, so it never gives way. Playing colours it; the work ring and the dots sit centred
       under it, the logo moving up to make room (owner: "centered below the logo"). -->
  {@const icon = pageCatalog(entry.kind)?.icon}
  {@const under = status.marker === "playing" ? "none" : status.marker}
  {#if open}<span class="plate" data-plate aria-hidden="true"></span>{/if}
  {#if icon}
    <span class="rail-logo" class:playing={status.marker === "playing"} class:lifted={under !== "none"} aria-hidden="true"
      ><Icon name={icon} size={20} /></span
    >
    <span class="rail-under">
      <SourceMarker marker={under} progress={status.progress} small />
    </span>
  {:else}
    <span class="key-name">{nameOf(entry)}</span>
    <span class="key-marker"><SourceMarker marker={status.marker} progress={status.progress} running={playing} /></span>
  {/if}
{/snippet}

<div class="source-nav" class:glide={appearance.navMotion} bind:this={root}>
<!-- The Switcher and the rail: the playlists show above the sources only when they come first. -->
{#if own && (rail || view === "switcher") && ownAt === 0}
  {@render own(false, list.length > 0)}
{/if}
{#if rail}
  <!-- The rail: a column of small keys, the open source on the plate. -->
  <div class="track rail-track" bind:this={track}>
    {#each list as entry (entry.key)}
      {@const open = entry.key === openKey}
      {@const status = statusOf(entry)}
      <button
        class="key rail-key"
        class:open
        class:marked={!pageCatalog(entry.kind)?.icon && status.marker !== "none"}
        bind:this={railButtons[entry.key]}
        aria-haspopup="menu"
        aria-expanded={flyKey === entry.key}
        aria-label={labelOf(entry, status)}
        title={nameOf(entry)}
        onclick={(event) => railClick(event, entry.key)}
        onpointerenter={() => pointAt(entry.key)}
        onpointerleave={() => flyIntent.leave()}
      >
        {@render railFace(entry, open, status)}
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
        <SourceMarker marker={status.marker} progress={status.progress} running={playing} icon={catalog?.icon} />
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
    <div
      class="track keys"
      class:compact={layout.prefs.keys !== "both"}
      role="tablist"
      aria-label={t("nav.sources")}
      tabindex="-1"
      onkeydown={onKeysKey}
      bind:this={track}
    >
      {#each list as entry (entry.key)}
        {@const open = entry.key === openKey}
        {@const status = statusOf(entry, false)}
        <button
          class="key"
          class:open
          class:arming={arming(entry.key)}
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
        >
          {@render keyFace(entry, open, status)}
        </button>
      {/each}
    </div>
    {#if openEntry}
      {@const status = statusOf(openEntry, false)}
      {#if status.text}<p class="key-status" title={openEntry.message}>{status.text}</p>{/if}
      {#key openEntry.key}
        <div
          class="source-pages"
          id="source-panel"
          role="tabpanel"
          aria-labelledby="source-tab-{openEntry.key}"
          data-pages-key={openEntry.key}
          data-pill-group
        >
          {@render pages(openEntry)}
        </div>
      {/key}
    {/if}
  {/if}
{:else}
  {#each list as entry, i (entry.key)}
    {#if own && i === ownAt}
      <!-- OxiTide's playlists at their place among the sources: one more block, so it glides
           with them when a source above opens or closes. -->
      <div class="own-block" data-source-key="@own">{@render own(i > 0, true)}</div>
    {/if}
    {@const open = expanded.includes(entry.key)}
    {@const status = statusOf(entry)}
    <!-- Each source moves as one block, so an opened source's pages travel with its name. Each
         name expands or collapses its own source (SB-D4). -->
    <div class="source" data-source-key={entry.key}>
      <button
        class="source-head"
        class:open
        class:arming={arming(entry.key)}
        aria-expanded={open}
        aria-controls={open ? `source-pages-${entry.key}` : undefined}
        aria-label={labelOf(entry, status)}
        onclick={() => toggleSource(entry.key)}
        use:dropZone={springZone(entry.key, open)}
        use:menuFor={sourceMenu}
      >
        <SourceMarker marker={status.marker} progress={status.progress} running={playing} icon={pageCatalog(entry.kind)?.icon} />
        <span class="source-name">{nameOf(entry)}</span>
        {#if status.text}<span class="status" title={entry.message}>{status.text}</span>{/if}
        <!-- Says the name opens and closes (hover and keyboard focus); `aria-expanded` says it to
             assistive tech. -->
        <span class="chev" aria-hidden="true"><Icon name="chevron-right" size={14} /></span>
      </button>
      {#if open}
        <div
          class="source-pages"
          id="source-pages-{entry.key}"
          role="group"
          aria-label={nameOf(entry)}
          data-pages-key={entry.key}
          data-pill-group
        >
          {@render pages(entry)}
        </div>
      {/if}
    </div>
  {/each}
{/if}
{#if own && !(rail || view === "switcher") && list.length > 0 && ownAt >= list.length}
  <div class="own-block" data-source-key="@own">{@render own(true, false)}</div>
{:else if own && (rail || view === "switcher") && ownAt > 0}
  {@render own(list.length > 0, false)}
{:else if own && list.length === 0 && !(rail || view === "switcher")}
  {@render own(false, false)}
{/if}
</div>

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
  /* A source's pages draw the current page's tint as a pill of its own, which glides to the
     next page opened in the same group (navMotion.ts); the content sits above it. */
  .nav-item.pilled {
    position: relative;
    isolation: isolate;
  }
  .nav-item.pilled.active,
  .nav-item.pilled.active:hover {
    background: transparent;
  }
  .pill {
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    pointer-events: none;
  }
  @media (forced-colors: active) {
    .nav-item.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  .source-nav {
    display: contents;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* A to-do count (Tag health's issues, SB-D12): the marker's 6px warning dot, then the number at
     full strength. Sizes (track counts, hidden playlists) stay muted; nothing shows at 0. */
  .todo {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    color: var(--text);
    font-size: 12px;
    font-weight: 700;
  }
  .todo::before {
    content: "";
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--warning);
  }
  @media (forced-colors: active) {
    .todo::before {
      background: CanvasText;
    }
  }

  /* A source's name: small caps, the open one at full strength. Its state, when it has one to
     say, sits at the row's end. */
  .source {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .source-head {
    position: relative;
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
  /* The open source's name keeps the hover too: a click closes it. */
  .source-head.open {
    color: var(--text);
  }
  .source-name,
  .key-name {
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
  /* Stacked's disclosure chevron (2026-12-16): at the row's end (after any state words), shown on
     hover and keyboard focus, pointing right while closed and down while open. Its slot is kept
     while hidden, so the words never shift under the pointer. */
  .chev {
    display: grid;
    flex: none;
    place-items: center;
    margin-left: -5px;
    color: var(--text-muted);
    opacity: 0;
  }
  .source-head:hover .chev,
  .source-head:focus-visible .chev {
    opacity: 1;
  }
  .source-head.open .chev {
    transform: rotate(90deg);
  }
  .glide .chev {
    transition:
      transform var(--dur-state) var(--ease-in-out),
      opacity var(--dur-micro) var(--ease-enter);
  }
  @media (prefers-reduced-motion: reduce) {
    .glide .chev {
      transition: none;
    }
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
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    border-radius: var(--radius-control);
    padding: 6px 9px 6px 40px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 500;
    text-align: left;
  }
  .more:hover {
    color: var(--text);
  }
  .more-label {
    flex: 1;
  }
  /* A size: how many entries the tree's Show more holds (SB-D12). */
  .more-count {
    font-size: 12px;
    opacity: 0.8;
  }

  /* Switcher: the sources as equal keys in a recessed track (they wrap to a second row when
     their names do not fit, SB-D3); the open one sits on a raised plate. Each key shows its
     source's logo, its name, or the name resting on the logo, centred: 48px keys with both,
     36px (Arrange's source rows) with one. */
  .track {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    /* 1px higher than centred, as the choice control's: the plate's shadow fills the gap
       under it (owner, 2026-12-17). */
    padding: 2px 3px 4px;
    border-radius: 11px;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .keys {
    margin-bottom: 4px;
  }
  .key {
    position: relative;
    display: grid;
    flex: 1 1 0;
    place-items: center;
    min-width: max-content;
    max-width: 100%;
    height: 48px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    line-height: 12px;
  }
  .keys.compact .key {
    height: 36px;
  }
  .key:hover,
  .key.open {
    color: var(--text);
  }
  /* The plate: the choice control's own (settings/Segmented.svelte, DESIGN §2.18), the raised
     surface with a 16% accent wash and the raised shadow, so every sliding plate matches. */
  .plate {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    background:
      linear-gradient(color-mix(in srgb, var(--accent) 16%, transparent), color-mix(in srgb, var(--accent) 16%, transparent)),
      var(--surface-raised);
    box-shadow: var(--shadow-raised);
    pointer-events: none;
  }
  .key-name {
    position: relative;
    z-index: 1;
    max-width: 100%;
    overflow: hidden;
    font-size: 12px;
    letter-spacing: 0.08em;
    text-overflow: ellipsis;
  }
  /* What a Switcher key shows (2026-12-18, owner). The logo is 22px alone and 20px under
     the name, which rests 1px over it (the logos' own top space makes that read as about
     4px). Playing colours the logo, or the name where it shows alone. */
  .key-face {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    max-width: 100%;
  }
  .key-word,
  .key-logo {
    position: relative;
    display: grid;
    place-items: center;
    max-width: 100%;
  }
  .key-word + .key-logo {
    margin-top: 1px;
  }
  .key-face.playing .key-logo,
  .key-face.playing[data-shows="name"] .key-name {
    color: var(--accent);
  }
  .glide .key-face .key-name,
  .glide .key-logo {
    transition: color var(--dur-state) var(--ease-in-out);
  }
  /* The work ring or a dot: the small marker (12px box, 10px ring), 5px after the logo, or
     the name where it shows alone, centred on it. */
  .key-badge {
    position: absolute;
    top: 50%;
    left: calc(100% + 5px);
    display: grid;
    transform: translateY(-50%);
    pointer-events: none;
  }
  @media (forced-colors: active) {
    .key-face.playing .key-logo,
    .key-face.playing[data-shows="name"] .key-name {
      color: Highlight;
    }
  }
  /* A rail key without a logo: its name, pushed up over the marker (below). */
  .key-marker {
    position: absolute;
    top: 50%;
    left: 50%;
    z-index: 1;
    display: grid;
    margin: -10px 0 0 -10px;
    transform: translateY(9px);
    pointer-events: none;
  }
  .glide .key-name {
    transition:
      transform 260ms var(--ease-in-out),
      color var(--dur-micro);
  }
  @media (forced-colors: active) {
    .track {
      outline: 1px solid GrayText;
    }
    .plate {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }

  /* A dragged track resting on a closed source: the drop ring and wash (the playlists' own),
     and with motion a fill sweeping across the name over the spring's dwell before it opens. */
  .source-head.arming,
  .key.arming,
  .more.arming {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
    color: var(--text);
  }
  .glide .arming::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    background: color-mix(in srgb, var(--accent) 20%, transparent);
    transform: scaleX(0);
    transform-origin: 0 50%;
    animation: arm-sweep 600ms linear forwards;
    pointer-events: none;
  }
  @keyframes arm-sweep {
    to {
      transform: scaleX(1);
    }
  }
  @media (forced-colors: active) {
    .arming {
      outline: 2px solid Highlight;
      outline-offset: -2px;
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

  /* The rail: the same keys, small and in one column; the plate slides up and down. */
  .rail-track {
    flex-direction: column;
    flex-wrap: nowrap;
    padding: 1px 2px 3px;
    border-radius: 10px;
  }
  .rail-key {
    flex: none;
    min-width: 0;
    width: 100%;
    height: 44px;
    padding: 0 2px;
    line-height: 10px;
  }
  .rail-key .key-name {
    font-size: 9px;
    letter-spacing: 0.02em;
  }
  .rail-key.marked .key-name {
    transform: translateY(-8px);
  }
  .rail-key .key-marker {
    transform: translateY(8px);
  }
  /* The logo, centred, in the key's colour; the accent while its source plays (no record and
     no push on the rail). */
  .rail-logo {
    position: relative;
    z-index: 1;
    display: grid;
    place-items: center;
  }
  .rail-logo.playing {
    color: var(--accent);
  }
  /* With a ring or a dot the logo moves 6px up, as a key's name does (the push), and the
     marker sits centred 2px under it, inside the 44px key. */
  .rail-logo.lifted {
    transform: translateY(-6px);
  }
  .glide .rail-logo {
    transition:
      transform 260ms var(--ease-in-out),
      color var(--dur-state) var(--ease-in-out);
  }
  /* The work ring and the dots: a 12px box centred under the logo. */
  .rail-under {
    position: absolute;
    top: 50%;
    left: 50%;
    z-index: 1;
    display: grid;
    margin: -6px 0 0 -6px;
    transform: translateY(12px);
    pointer-events: none;
  }
  @media (forced-colors: active) {
    .rail-logo.playing {
      color: Highlight;
    }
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
    backdrop-filter: blur(var(--glass-blur)) var(--glass-frost,);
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
