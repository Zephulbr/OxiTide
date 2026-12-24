<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type OxitidePlaylist } from "../api";
  import { appearance } from "../appearance.svelte";
  import { createHoverIntent } from "../hoverIntent.svelte";
  import { edgeFade } from "../edgeFade";
  import type { Route } from "../nav.svelte";
  import type { Nav } from "../nav.svelte";
  import type { CollectionActions } from "../collectionActions.svelte";
  import type { CollectionTree } from "../collection.svelte";
  import { menu, menuButton, type MenuItem } from "../menu.svelte";
  import { capturePill, playPill, type PillSnapshot } from "../navMotion";
  import type { PlaylistActions } from "../playlists.svelte";
  import { dragDrop, dropZone, type DropZone } from "../dragDrop.svelte";
  import { getM3u8Transfer } from "../m3u8Transfer.svelte";
  import { deletedPlaylists } from "../deletedPlaylists.svelte";
  import { oxitidePlaylists } from "../oxitidePlaylists.svelte";
  import { oxitidePlaylistDropZone, playlistDropKey } from "../playlistDrop";
  import { isOxitidePlaylistRef } from "../refs";
  import { treeShowsPlaylist } from "../playlistSort";
  import { playlistView } from "../playlistView.svelte";
  import { playSource, playlistRowState } from "../playSource.svelte";
  import {
    applySubsetOrder,
    arrangeOwn,
    moveSection as moveSection_,
    ownRestRows,
    ownShownAt,
    sidebarLayout,
  } from "../sidebarLayout.svelte";
  import { pageCatalog, routeSourceKey } from "../sidebarPages";
  import { sources, type SourceEntry } from "../sources.svelte";
  import Icon from "./Icon.svelte";
  import Logo from "./Logo.svelte";
  import OwnArrange from "./OwnArrange.svelte";
  import OxitidePlaylistCover from "./OxitidePlaylistCover.svelte";
  import SidebarArrange from "./SidebarArrange.svelte";
  import SourceNav from "./SourceNav.svelte";
  import TreeRow from "./TreeRow.svelte";
  import UpdateBadge from "./UpdateBadge.svelte";
  import { arrangeRequest } from "../shellRequests.svelte";
  import { updates } from "../updates.svelte";
  import { t } from "../i18n.svelte";

  let {
    nav,
    rail: collapsed,
    hoverExpand = false,
    onToggleRail,
    collection,
    playlistActions,
    actions,
    playing = false,
    nowSource = null,
    onError,
    updateCard = false,
  }: {
    nav: Nav;
    /// Collapsed to the icon rail (the user's choice or a narrow window).
    rail: boolean;
    /// ui.hover_panels: hovering the collapsed rail expands it as an overlay.
    hoverExpand?: boolean;
    /// Playback is running (spins the playing playlist's mark).
    playing?: boolean;
    /// The source key of the current track, playing or paused (its source shows it: its logo
    /// coloured, or the record).
    nowSource?: string | null;
    /// A change the sidebar could not save (the sources' order).
    onError?: (failure: unknown) => void;
    /// The system frame has no caption band: a waiting update shows here,
    /// under Settings (update flow spec UF-D7).
    updateCard?: boolean;
    onToggleRail: () => void;
    collection: CollectionTree;
    playlistActions: PlaylistActions;
    actions: CollectionActions;
  } = $props();

  // Hover-expand: the rail opens to full width over the page (its grid column
  // stays rail-wide, so nothing reflows) and plays a short reverse on close.
  // A context menu opened from it holds it open until the menu closes.
  const PEEK_OUT_MS = 140;
  const peekIntent = createHoverIntent({ isHeld: () => menu.open !== null });
  const canPeek = $derived(collapsed && hoverExpand);
  let closing = $state(false);
  /// A drag that rests on the collapsed rail opens it, hover panels or not,
  /// until the drag ends (drag-to-playlist spec DD-D9).
  let dragPeek = $state(false);
  const peek = $derived((canPeek && (peekIntent.open || closing)) || (collapsed && dragPeek));
  const rail = $derived(collapsed && !peek);

  $effect(() => {
    if (dragDrop.active === null) dragPeek = false;
  });

  let scrollEl = $state<HTMLElement | null>(null);
  let ghostEl = $state<HTMLElement | null>(null);

  // The current page's pill glides to the next page in the same group (the shared pages, or
  // one source's pages) and swaps with a short fade between groups (DESIGN §2.17).
  let pillBefore: PillSnapshot | null = null;
  $effect.pre(() => {
    void nav.route;
    untrack(() => (pillBefore = capturePill(scrollEl)));
  });
  $effect(() => {
    void nav.route;
    untrack(() => {
      playPill(scrollEl, pillBefore, { layer: ghostEl, over: scrollEl, motion: appearance.navMotion });
      pillBefore = null;
    });
  });

  const RAIL_SPRING_MS = 400;
  const sidebarZone = $derived<DropZone>({
    key: "sidebar",
    scroller: () => scrollEl,
    spring: collapsed && !peek ? { ms: RAIL_SPRING_MS, open: () => (dragPeek = true) } : undefined,
  });

  $effect(() => {
    if (!canPeek) untrack(() => peekIntent.reset());
  });

  // Pre-DOM, so the close starts in the same update that drops the open
  // state; never a rail frame (its collapse button over the logo) in between.
  let wasOpen = false;
  $effect.pre(() => {
    const open = peekIntent.open;
    const animate = wasOpen && !open && canPeek && !appearance.reducedMotion;
    wasOpen = open;
    if (!animate) return;
    closing = true;
    const timer = setTimeout(() => (closing = false), PEEK_OUT_MS);
    return () => {
      clearTimeout(timer);
      closing = false;
    };
  });

  function onPointerEnter() {
    // Back in mid-close: reopen at once rather than snapping to the rail first.
    if (canPeek) peekIntent.enter(closing);
  }

  // ---- The sources block (spec 2026-12-09 sidebar sources) ----

  const layout = sidebarLayout();

  /// Before the list first loads, TIDAL shows as it always has.
  const FALLBACK: SourceEntry = {
    key: "tidal",
    kind: "tidal",
    name: "TIDAL",
    state: "ready",
    caps: { search: true, library: true, favorites: true, lyrics: true, artwork: true, tag_editing: false },
  };

  /// A reorder shows at once, while `set_source_order` answers.
  let orderOverride = $state<string[] | null>(null);
  let pendingOrders = 0;
  const ordered = $derived.by((): readonly SourceEntry[] => {
    if (sources.list.length === 0) return [FALLBACK];
    if (orderOverride === null) return sources.list;
    const byKey = new Map(sources.list.map((entry) => [entry.key, entry]));
    const next = orderOverride.map((key) => byKey.get(key)).filter((entry) => entry !== undefined);
    return next.length === sources.list.length ? next : sources.list;
  });
  /// The sources the sidebar can show: on (V2-D11: a disabled source's group is hidden), and of
  /// a kind that has pages here.
  const arrangeable = $derived(
    ordered.filter((entry) => entry.state !== "disabled" && pageCatalog(entry.kind) !== undefined),
  );
  const shown = $derived(arrangeable.filter((entry) => !layout.prefs.hidden.includes(entry.key)));
  /// The selected source while it shows, else the first: the one on the Switcher's and the
  /// rail's plate.
  const openKey = $derived(
    shown.some((entry) => entry.key === layout.prefs.open) ? layout.prefs.open : (shown[0]?.key ?? null),
  );
  /// Stacked: the sources shown expanded, each opened and closed on its own (SB-D4). Until the
  /// first toggle, the selected one.
  const expandedKeys = $derived(
    (layout.prefs.expanded ?? (openKey === null ? [] : [openKey])).filter((key) =>
      shown.some((entry) => entry.key === key),
    ),
  );
  const stacked = $derived(layout.prefs.view === "stacked" && !rail);

  /// A click on a source: in Stacked it expands or collapses that one; in the Switcher and the
  /// rail it selects it.
  function openSource(key: string) {
    if (stacked) layout.toggle(key, expandedKeys);
    else layout.setOpen(key);
  }

  /// A drag resting on a closed source opens it (SB-D5): in Stacked, expanded beside the others.
  function springSource(key: string) {
    layout.setOpen(key, stacked ? expandedKeys : undefined);
  }

  /// The open source follows the page: opening a Local album from Home opens Local (in Stacked,
  /// expanded beside the others).
  $effect(() => {
    const key = routeSourceKey(nav.route);
    if (key === null) return;
    untrack(() => {
      if (shown.some((entry) => entry.key === key)) layout.setOpen(key, stacked ? expandedKeys : undefined);
    });
  });

  /// Where OxiTide's playlists show among the sources shown (their stored place counts the
  /// hidden ones too, so hiding a source never moves them).
  const ownAt = $derived(
    ownShownAt(
      arrangeable.map((entry) => entry.key),
      layout.prefs.hidden,
      layout.prefs.ownAt,
    ),
  );

  /// Moves a section in Arrange's list (the sources, with the playlists at their place). The
  /// playlists' place is stored here; a change of the sources' own order goes to config, where
  /// the sources the sidebar does not list keep their places (Settings → Sources shows it too).
  function moveSection(from: number, to: number) {
    if (from === to) return;
    const subset = arrangeable.map((entry) => entry.key);
    const next = moveSection_(subset, layout.prefs.ownAt, from, to);
    layout.setOwnAt(next.ownAt);
    if (next.keys.some((key, i) => key !== subset[i])) {
      void writeOrder(applySubsetOrder(ordered.map((entry) => entry.key), subset, next.keys));
    }
  }

  async function writeOrder(keys: string[]) {
    orderOverride = keys;
    pendingOrders += 1;
    try {
      sources.apply(await api.setSourceOrder(keys));
    } catch (failure) {
      onError?.(failure);
    } finally {
      pendingOrders -= 1;
      if (pendingOrders === 0) orderOverride = null;
    }
  }

  // ---- Arrange sidebar: one mode for OxiTide's playlists and the sources block ----

  let arranging = $state(false);
  // The rail has no arrange mode; collapsing the sidebar ends it.
  const arrange = $derived(arranging && !rail);
  $effect(() => {
    if (rail) arranging = false;
  });
  let arrangeButton = $state<HTMLButtonElement | null>(null);
  let doneButton = $state<HTMLButtonElement | null>(null);

  async function startArranging() {
    arranging = true;
    await tick();
    doneButton?.focus();
  }

  // The Welcome screen's "Arrange my sidebar".
  $effect(() => {
    if (rail || !arrangeRequest.pending) return;
    untrack(() => {
      if (arrangeRequest.take()) void startArranging();
    });
  });

  async function stopArranging() {
    arranging = false;
    await tick();
    arrangeButton?.focus();
  }

  /// Esc ends Arrange from anywhere in it (a drag in progress takes its own Esc first; an open
  /// tip takes it before Arrange does).
  function onArrangeKey(event: KeyboardEvent) {
    if (!arrange || event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    if (tipShown) {
      closeTip();
      return;
    }
    void stopArranging();
  }

  // ---- Arrange's tip: how arranging works ----

  let tipButton = $state<HTMLButtonElement | null>(null);
  let tipHover = $state(false);
  let tipFocus = $state(false);
  /// A click keeps it open (touch has no hover), until Esc, a second click or a click elsewhere.
  let tipPinned = $state(false);
  const tipShown = $derived(arrange && (tipPinned || tipHover || tipFocus));

  function closeTip() {
    tipPinned = false;
    tipHover = false;
    tipFocus = false;
  }

  function onWindowPointerDown(event: PointerEvent) {
    if (!tipShown || !(event.target instanceof Node)) return;
    if (tipButton?.contains(event.target) || document.getElementById("arrange-tip")?.contains(event.target)) return;
    closeTip();
  }

  $effect(() => {
    if (!arrange) untrack(closeTip);
  });

  // ---- OxiTide's own playlists ----

  /// M3U8 import (V2-D22); absent outside the app (a component under test).
  const m3u8 = getM3u8Transfer();

  /// OxiTide's own playlists, the backend's order (most recently changed first).
  const own = $derived(oxitidePlaylists.list);
  /// The OxiTide playlist the current page shows, if any.
  const ownOpen = $derived(
    nav.route.name === "playlist" && isOxitidePlaylistRef(nav.route.id) ? nav.route.id : null,
  );
  /// Pinned first, then the rest; the line keeps `split` of them (SB-D11). Pins of playlists
  /// the list lacks (deleted, or a list not loaded yet) are skipped here and kept in storage.
  const ownArranged = $derived(arrangeOwn(own, layout.prefs.own));
  const ownPinned = $derived(new Set(ownArranged.pinned));
  /// At rest: the rows above the line (all with Show more open), plus the playlist played from
  /// and the one open, so either always has a row (SB-D6's one record relies on it).
  const ownRest = $derived(ownRestRows(ownArranged, layout.prefs.own.more, [playSource.playlistId, ownOpen]));
  const ownMoreShown = $derived(ownRest.hasMore && (layout.prefs.own.more || ownRest.hidden > 0));

  /// A dragged track resting on Show more opens it, as on a closed source (SB-D5), so every
  /// playlist stays a drop target.
  const OWN_MORE_ZONE = "own-more";
  const OWN_SPRING_MS = 600;
  const ownMoreZone = $derived<DropZone>(
    layout.prefs.own.more
      ? { key: OWN_MORE_ZONE }
      : { key: OWN_MORE_ZONE, spring: { ms: OWN_SPRING_MS, open: () => layout.setOwnMore(true) } },
  );

  function ownRowMenu(p: OxitidePlaylist): MenuItem[] {
    const pinned = layout.prefs.own.pinned.includes(p.id);
    return [
      { id: "open", label: t("menu.open"), icon: "list-music", run: () => nav.goto({ name: "playlist", id: p.id }) },
      {
        id: "pin",
        label: pinned ? t("nav.own.unpin") : t("nav.own.pin"),
        icon: pinned ? "pin-off" : "pin",
        run: () => layout.setPinned(p.id, !pinned),
      },
      { id: "arrange-sidebar", label: t("nav.arrange.title"), icon: "pencil", divider: true, run: () => void startArranging() },
    ];
  }

  // ---- One record in the sidebar (SB-D6) ----

  const playlistPrefs = playlistView();
  /// The playlist the queue was started from has a row the sidebar lists: an OxiTide playlist
  /// (always listed), or a TIDAL playlist while TIDAL is open and its tree draws the row (not
  /// inside a closed folder, not filtered out). A row scrolled out of view still counts, so the
  /// record never jumps while scrolling. The rail lists no rows: its source key keeps the record.
  /// That row then holds the record; a source drawn with its logo keeps the logo coloured, and
  /// only one drawn with the record gives it up (`showsCurrent`).
  const rowHoldsRecord = $derived.by(() => {
    const id = playSource.playlistId;
    if (rail || id === null) return false;
    if (own.some((p) => p.id === id)) return true;
    if (arrange || collection.error) return false;
    // TIDAL's tree shows under TIDAL while it is expanded (Stacked) or selected (the Switcher).
    const tidalOpen = shown.some(
      (entry) => entry.kind === "tidal" && (stacked ? expandedKeys.includes(entry.key) : entry.key === openKey),
    );
    return tidalOpen && treeShowsPlaylist(collection, playlistPrefs.prefs.filter, id);
  });

  function dropStateOf(id: string): "target" | "refused" | null {
    if (dragDrop.targetKey !== playlistDropKey(id)) return null;
    return dragDrop.verdict?.ok ? "target" : "refused";
  }

  /// Recently deleted (BK-D18): its row is there while something is in it, or it is open.
  const binned = $derived(deletedPlaylists.list.length);
  const binOpen = $derived(nav.route.name === "deleted-playlists");

  /// The collapsed rail has room for one icon: it lists the playlists in a menu, pinned first.
  function openOwnMenu(button: HTMLElement) {
    const rect = button.getBoundingClientRect();
    const items: MenuItem[] = [
      ...ownArranged.order.map((p) => ({
        id: p.id,
        label: p.name,
        icon: ownPinned.has(p.id) ? ("pin" as const) : ("list-music" as const),
        selected: ownOpen === p.id,
        run: () => nav.goto({ name: "playlist", id: p.id }),
      })),
      {
        id: "new-oxitide-playlist",
        label: t("picker.newPlaylist"),
        icon: "list-plus" as const,
        divider: own.length > 0,
        run: () => playlistActions.openCreateOxitide(),
      },
      ...(m3u8
        ? [
            {
              id: "import-m3u8",
              label: t("m3u8.import"),
              icon: "download" as const,
              disabled: m3u8.busy,
              run: () => void m3u8.importPlaylist(),
            },
          ]
        : []),
      ...(binned > 0
        ? [
            {
              id: "deleted-playlists",
              label: t("route.deletedPlaylists"),
              icon: "trash-2" as const,
              divider: true,
              selected: binOpen,
              run: () => nav.goto({ name: "deleted-playlists" }),
            },
          ]
        : []),
    ];
    menu.show(rect.right + 4, rect.top, items, button);
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} />

<!-- A pinned playlist row's end: the pin, shown on the row's hover and keyboard focus. -->
{#snippet pinMark()}
  <span class="pin-mark" aria-hidden="true"><Icon name="pin" size={14} /></span>
{/snippet}

{#snippet navItem(route: Route, label: string, icon: "home" | "search" | "history" | "settings", title: string = label)}
  {@const active = nav.route.name === route.name}
  <button class="nav-item pilled" class:active aria-current={active ? "page" : undefined} onclick={() => nav.goto(route)} {title} aria-label={label}>
    {#if active}<span class="pill" data-pill aria-hidden="true"></span>{/if}
    <Icon name={icon} />{#if !rail}<span>{label}</span>{/if}
  </button>
{/snippet}

<nav
  class="sidebar"
  class:rail
  class:peek
  class:closing
  onpointerenter={onPointerEnter}
  onpointerleave={() => peekIntent.leave()}
  use:dropZone={sidebarZone}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scroll edge-fade" bind:this={scrollEl} use:edgeFade={{ watchChildren: true }} onkeydown={onArrangeKey}>
    <div class="top">
      <h1 class="wordmark" aria-label="OxiTide">
        <Logo size={28} />{#if !rail}OxiTide{/if}
      </h1>
      <div class="top-actions">
        <!-- Back and forward sit by the wordmark (2026-12-16; they had a row of their own).
             While arranging they rest with the shared pages. -->
        {#if !rail}
          <button class="top-btn" disabled={!nav.canBack || arrange} onclick={() => nav.back()} title={t("nav.backHint", { key: "Alt+←" })} aria-label={t("nav.back")}><Icon name="chevron-left" size={18} /></button>
          <button class="top-btn" disabled={!nav.canForward || arrange} onclick={() => nav.forward()} title={t("nav.forwardHint", { key: "Alt+→" })} aria-label={t("nav.forward")}><Icon name="chevron-right" size={18} /></button>
        {/if}
        <!-- Labelled from the collapsed state: on a hover-expanded rail it pins
             the sidebar open. -->
        <button
          class="collapse top-btn"
          onclick={onToggleRail}
          aria-label={collapsed ? t("nav.expandSidebar") : t("nav.collapseSidebar")}
          title={t(collapsed ? "nav.expandSidebarHint" : "nav.collapseSidebarHint", { key: "Ctrl+B" })}
        ><Icon name={collapsed ? "panel-left-open" : "panel-left-close"} size={18} /></button>
      </div>
    </div>

    <!-- While arranging, the shared pages rest (dimmed and inert). -->
    <div class="shared" class:resting={arrange} inert={arrange}>
      <!-- Shared by every source (V2-D11): the combined Home, Explore (every source's search,
           T32), History and Settings. TIDAL's Feed is one of TIDAL's pages. -->
      <div class="shared-pages" data-pill-group>
        {@render navItem({ name: "home" }, t("route.home"), "home")}
        {@render navItem({ name: "explore" }, t("route.explore"), "search", t("nav.exploreHint", { key: "Ctrl+F" }))}
        {@render navItem({ name: "history", tab: "stats" }, t("route.history"), "history")}
        {@render navItem({ name: "settings" }, t("route.settings"), "settings")}
      </div>
      {#if updateCard}<UpdateBadge {updates} placement="sidebar" {rail} />{/if}
    </div>

    <!-- The first rule under the shared pages holds the way into Arrange sidebar, whatever sits
         under it (2026-12-17: the playlists may sit anywhere among the sources, or be hidden). -->
    {#if rail}
      <div class="divider" role="separator"></div>
    {:else if arrange}
      <!-- Arrange sidebar's bar sits where its pencil was, over everything it arranges. -->
      <div class="arrange-bar">
        <span class="arrange-title">{t("nav.arrange.title")}</span>
        <!-- How arranging works, in a tip (2026-12-17): it opens on hover and keyboard focus,
             a click keeps it open (touch), and Esc or a click elsewhere closes it. The text stays
             in the document while hidden: the rows' `aria-describedby` points at it. -->
        <button
          class="mini tip-toggle"
          bind:this={tipButton}
          aria-expanded={tipShown}
          aria-controls="arrange-tip"
          aria-label={t("nav.arrange.tipLabel")}
          onpointerenter={() => (tipHover = true)}
          onpointerleave={() => (tipHover = false)}
          onfocus={() => (tipFocus = true)}
          onblur={() => (tipFocus = false)}
          onclick={() => (tipPinned ? closeTip() : (tipPinned = true))}
        >
          <Icon name="info" size={16} />
        </button>
        <p id="arrange-tip" class="arrange-tip" hidden={!tipShown}>{t("nav.arrange.tip")}</p>
        <button class="mini" onclick={() => layout.reset()} title={t("nav.collection.reset")} aria-label={t("nav.arrange.resetLabel")}>
          <Icon name="undo-2" size={16} />
        </button>
        <button class="mini done" bind:this={doneButton} onclick={stopArranging} title={t("common.done")} aria-label={t("nav.arrange.doneLabel")}>
          <Icon name="check" size={16} />
        </button>
      </div>
    {:else}
      <div class="own-rule">
        <span class="rule-line"></span>
        <button
          class="mini arrange-toggle"
          bind:this={arrangeButton}
          onclick={startArranging}
          title={t("nav.arrange.title")}
          aria-label={t("nav.arrange.title")}
        >
          <Icon name="pencil" size={14} />
        </button>
      </div>
    {/if}
    <!-- OxiTide's own playlists (V2-D21, V2-D11): a section among the sources (2026-12-17),
         drawn where it sits (SourceNav places it), with a rule toward each source beside it.
         On the rail they are one menu button. -->
    {#snippet ownSection(above: boolean, below: boolean)}
      {#if above}<div class="divider" role="separator"></div>{/if}
      {#if rail}
        <button
          class="nav-item"
          class:active={ownOpen !== null || binOpen}
          aria-current={ownOpen !== null || binOpen ? "page" : undefined}
          aria-haspopup="menu"
          use:menuButton={openOwnMenu}
          title={t("nav.oxitidePlaylists")}
          aria-label={t("nav.oxitidePlaylists")}
        >
          <Icon name="list-music" />
        </button>
      {:else}
      <div class="playlist-head">
        <span class="playlist-title" id="own-playlists-head">{t("nav.oxitidePlaylists")}</span>
        {#if !arrange}
          <button class="mini" onclick={() => playlistActions.openCreateOxitide()} title={t("picker.newPlaylist")} aria-label={t("picker.newPlaylist")}>
            <Icon name="plus" size={16} />
          </button>
          {#if m3u8}
            <button
              class="mini"
              disabled={m3u8.busy}
              onclick={() => void m3u8.importPlaylist()}
              title={t("m3u8.import")}
              aria-label={t("m3u8.import")}
            >
              <Icon name="download" size={16} />
            </button>
          {/if}
        {/if}
      </div>
        <div class="own" role="group" aria-labelledby="own-playlists-head">
          {#each ownRest.rows as p (p.id)}
            {@const route = { name: "playlist", id: p.id } as Route}
            {@const active = ownOpen === p.id}
            {@const state = playlistRowState(playSource.playlistId === p.id, active)}
            {@const drop = dropStateOf(p.id)}
            {@const adding = dragDrop.pending.has(playlistDropKey(p.id))}
            {@const marked = state === "source" || state === "source-active"}
            <!-- TIDAL's playlist row (2026-12-17): the cover is the entries' mosaic, and a pinned
                 row ends in a pin. -->
            <TreeRow
              title={p.name}
              count={p.count}
              label={marked
                ? t("nav.playlistWithStatus", { playlist: p.name, status: t(playing ? "nav.source.playing" : "nav.source.paused") })
                : undefined}
              active={state === "active" || state === "source-active"}
              source={marked}
              current={active}
              {drop}
              {adding}
              {marked}
              {playing}
              onclick={() => nav.goto(route)}
              zone={oxitidePlaylistDropZone(p, playlistActions, () => nav.goto(route))}
              drag={() => ({ kind: "collection", target: { kind: "playlist", id: p.id, title: p.name }, cover: p.covers[0] ?? null })}
              menu={() => ownRowMenu(p)}
              trailing={ownPinned.has(p.id) ? pinMark : undefined}
            >
              {#snippet thumb()}
                <OxitidePlaylistCover arts={p.covers} size={160} radius={6} />
              {/snippet}
            </TreeRow>
          {/each}
          {#if own.length === 0 && oxitidePlaylists.loaded}
            <p class="muted own-empty">{t("nav.oxitideEmpty")}</p>
          {/if}
        </div>
        {#if ownMoreShown && !arrange}
          {@const more = layout.prefs.own.more}
          <button
            class="more"
            class:arming={dragDrop.springing === OWN_MORE_ZONE}
            class:glide={appearance.navMotion}
            aria-expanded={more}
            aria-label={more ? undefined : t("nav.own.showMore", { count: ownRest.hidden })}
            aria-describedby="own-playlists-head"
            onclick={() => layout.setOwnMore(!more)}
            use:dropZone={ownMoreZone}
          >
            <span>{more ? t("nav.showLess") : t("nav.showMore")}</span>
            {#if !more}<span class="more-count tnum" aria-hidden="true">{ownRest.hidden}</span>{/if}
            <Icon name={more ? "chevron-up" : "chevron-down"} size={16} />
          </button>
        {/if}
        <!-- The way into Recently deleted (BK-D18), only while something is in it. -->
        {#if (binned > 0 || binOpen) && !arrange}
          <button
            class="bin"
            class:active={binOpen}
            aria-current={binOpen ? "page" : undefined}
            onclick={() => nav.goto({ name: "deleted-playlists" })}
          >
            <Icon name="trash-2" size={16} />
            <span>{t("route.deletedPlaylists")}</span>
            <span class="more-count tnum">{binned}</span>
          </button>
        {/if}
      {/if}
      {#if below}<div class="divider" role="separator"></div>{/if}
    {/snippet}

    <!-- Arrange's playlists section, opened: their pins and line (SB-D11). -->
    {#snippet ownArrange()}
      {#if own.length > 0}
        <OwnArrange arranged={ownArranged} {layout} playingFrom={playSource.playlistId} {playing} />
      {:else if oxitidePlaylists.loaded}
        <p class="muted own-empty">{t("nav.oxitideEmpty")}</p>
      {/if}
    {/snippet}

    <div class="sources">
      {#if arrange}
        <SidebarArrange
          list={arrangeable}
          hidden={layout.prefs.hidden}
          view={layout.prefs.view}
          {layout}
          initialOpen={openKey}
          {nowSource}
          recordHeld={rowHoldsRecord}
          {playing}
          {collection}
          onMoveSection={moveSection}
          ownBody={ownArrange}
        />
      {:else}
        <SourceNav
          {nav}
          {rail}
          hoverFlyouts={!canPeek}
          view={layout.prefs.view}
          list={shown}
          {openKey}
          expanded={expandedKeys}
          onOpen={openSource}
          onSpring={springSource}
          onArrange={startArranging}
          {nowSource}
          recordHeld={rowHoldsRecord}
          {playing}
          {collection}
          {playlistActions}
          {actions}
          {layout}
          scroller={scrollEl}
          ghosts={ghostEl}
          own={layout.prefs.ownHidden ? undefined : ownSection}
          {ownAt}
        />
      {/if}
    </div>
  </div>
  <!-- What just left the sources block (an old source's pages, the last page's pill) fades
       here, over the scroll area, so it never adds to the scroll height. -->
  <div class="ghosts" bind:this={ghostEl} aria-hidden="true"></div>
</nav>

<style>
  .sidebar {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: calc(var(--font-body-size) + 1px);
  }
  /* Laid over the scroll area when something fades in it (navMotion.ts). */
  .ghosts {
    position: absolute;
    z-index: 2;
    overflow: hidden;
    pointer-events: none;
  }
  /* Nav + playlist tree share one scroll area; the tree must not shrink as a
     flex item or its rows spill out of the box (the old footer bug). */
  .scroll {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    /* Bleed over the sidebar padding so scrolled rows span edge to edge,
       while the inner padding keeps the 12px gutters. The bottom clearance
       lets the playlist tree scroll clear of the floating player bar
       (none when the bar floats over the main column only, app.css). */
    margin: -12px -12px 0;
    padding: 12px 12px calc(var(--sidebar-clear, var(--player-height)) + 12px);
    /* An opened source's name keeps its place by itself (navMotion.ts); the browser's own
       anchoring would fight it. */
    overflow-anchor: none;
    /* The list edge fade (app.css): hidden past the player bar's top edge. */
    --fade-clear: var(--sidebar-clear, var(--player-height));
  }
  .shared,
  .sources {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex-shrink: 0;
  }
  .shared {
    transition: opacity var(--dur-state) var(--ease-enter);
  }
  .shared.resting {
    opacity: 0.38;
  }
  /* 22px between the top row and Home with the column's 2px gap (2026-12-18, owner: the
     pages started too close under the wordmark). The rail keeps it, so nothing moves up or
     down as the sidebar collapses or expands. */
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 20px;
  }
  .top-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .wordmark {
    display: flex;
    align-items: center;
    gap: 9px;
    /* The wordmark is brand lettering: always Manrope, whatever the
       Typeface pick. */
    font-family: "Manrope", var(--font-ui);
    font-size: 21px;
    font-weight: 800;
    margin: 0;
    /* As tall as the mark, with or without the name beside it, so the mark
       never moves vertically as the sidebar collapses or expands. */
    line-height: 28px;
    /* The rail's centred spot for the mark ((40px - 28px) / 2), so it never
       moves as the sidebar collapses, expands or peeks. */
    padding-left: 6px;
    letter-spacing: 0.01em;
    transition: opacity var(--dur-micro) var(--ease-enter);
  }
  /* Back, forward and collapse beside the wordmark: 26px squares, 2px apart. (In the rail the
     collapse button covers the logo instead, below.) */
  .sidebar:not(.rail) .top-btn {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: var(--radius-control);
  }
  .sidebar:not(.rail) .top-btn:not(:disabled):hover {
    background: var(--surface-2);
  }
  .top-btn:disabled {
    opacity: 0.38;
  }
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
  .shared-pages {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  /* The shared pages draw the current page's tint as a pill of its own (as a source's pages
     do), so it can glide between them; the content sits above it. */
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
  /* Windows contrast themes (A-3): the current page is framed (the tint is
     dropped). */
  @media (forced-colors: active) {
    .nav-item.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
  /* Never shrinks: it sits in the scroll column, which TIDAL's tree overflows. */
  .divider {
    flex-shrink: 0;
    height: 1px;
    background: var(--line);
    margin: 8px 4px;
  }
  /* The divider above OxiTide's playlists, with Arrange sidebar's pencil at its end. The pencil
     shows while the pointer is over the sidebar (or it has the focus); the line stops short of
     it. The divider above the sources is plain. */
  .own-rule {
    position: relative;
    display: flex;
    flex-shrink: 0;
    align-items: center;
    height: 17px;
    margin: 0 4px;
  }
  .rule-line {
    flex: 1;
    height: 1px;
    background: var(--line);
  }
  .arrange-toggle {
    position: absolute;
    top: 50%;
    right: 1px;
    opacity: 0;
    transform: translateY(-50%);
    transition: opacity var(--dur-micro) var(--ease-enter);
  }
  .scroll:hover .arrange-toggle,
  .arrange-toggle:focus-visible {
    opacity: 1;
  }
  .scroll:hover .rule-line,
  .own-rule:has(.arrange-toggle:focus-visible) .rule-line {
    margin-right: 30px;
  }
  /* Arrange sidebar's bar: its name with Reset and Done, on an accent-edged plate. */
  .arrange-bar {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 2px;
    margin: 4px 0 2px;
    padding: 5px 5px 5px 10px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 24%, transparent);
    color: var(--text);
    font-size: 13px;
    font-weight: 700;
  }
  .arrange-bar {
    position: relative;
  }
  .arrange-title {
    flex: 0 1 auto;
    min-width: 0;
  }
  /* The (i) sits beside the title; Reset and Done keep the bar's end. */
  .tip-toggle {
    margin-right: auto;
  }
  .tip-toggle[aria-expanded="true"] {
    background: var(--surface-2);
    color: var(--text);
  }
  /* The tip, under the bar: the floating recipe on a solid sheet (8% accent over the opaque
     `--bg`), since it sits over the sidebar's own text, which any see-through fill let show.
     The edge and the lift are the open list's (DESIGN §2.19). */
  .arrange-tip {
    --tip-fill: color-mix(in srgb, var(--accent) 8%, var(--bg));
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    z-index: 40;
    margin: 0;
    padding: 9px 11px;
    border: 1px solid transparent;
    border-radius: 12px;
    background:
      linear-gradient(var(--tip-fill), var(--tip-fill)) padding-box,
      var(--edge-lit) border-box;
    backdrop-filter: blur(var(--glass-blur)) saturate(1.6) var(--glass-frost,);
    box-shadow: var(--shadow-glass);
    color: var(--text);
    font-size: 12.5px;
    font-weight: 500;
    line-height: 1.45;
    animation: list-drop 170ms var(--ease-enter);
  }
  .arrange-tip[hidden] {
    display: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .arrange-tip {
      animation: none;
    }
  }
  .mini.done {
    color: var(--accent);
  }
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
  /* OxiTide's playlists: TIDAL's playlist rows (TreeRow), no gap between them, as in
     the tree. A pinned row ends in a quiet pin, centred on the two lines of text, shown
     while the pointer is on the row or it has the keyboard focus (2026-12-18). Its place
     is kept while hidden, so the name never shifts. */
  .own {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
  }
  .pin-mark {
    display: grid;
    flex: none;
    color: var(--text-muted);
    opacity: 0;
    transition: opacity var(--dur-micro) var(--ease-enter);
  }
  .own :global(.row:hover .pin-mark),
  .own :global(.row:focus-visible .pin-mark) {
    opacity: 0.8;
  }
  .own-empty {
    margin: 0;
    padding: 2px 9px 6px;
    font-size: 12.5px;
  }
  /* Show more / Show less under the playlists shown, as under TIDAL's tree (its label at
     40px). Collapsed, it counts what it holds. */
  .more {
    position: relative;
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 9px 6px 40px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 500;
    text-align: left;
  }
  .more > span:first-child {
    flex: 1;
  }
  .more:hover {
    color: var(--text);
  }
  .more-count {
    font-size: 12px;
    opacity: 0.8;
  }
  /* Recently deleted, at the end of the playlists: quieter than one of them. Its icon stands
     where their covers do. */
  .bin {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 11px;
    width: 100%;
    padding: 7px 9px 7px 7px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 500;
    text-align: left;
  }
  .bin > :global(svg) {
    flex: none;
    width: calc(var(--thumb-size) + 14px);
  }
  .bin > span:not(.more-count) {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bin:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .bin.active {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  /* A dragged track resting on it: the drop ring and wash, and with motion a fill sweeping
     across it over the spring's dwell before it opens (a closed source's, SB-D5). */
  .more.arming {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
    color: var(--text);
  }
  .more.glide.arming::after {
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
    .bin.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
    .more.arming {
      outline: 2px solid Highlight;
      outline-offset: -2px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .shared,
    .arrange-toggle,
    .pin-mark {
      transition: none;
    }
  }
  .rail .nav-item {
    justify-content: center;
    padding: 10px 0;
  }
  .rail .top {
    position: relative;
    justify-content: center;
  }
  .rail .wordmark {
    padding-left: 0;
  }
  .rail .collapse {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    opacity: 0;
    color: var(--text-muted);
    /* Hides at once: the button lands here visible when the sidebar collapses
       (Ctrl+B, the button, a hover close), and app.css's opacity fade would
       show it over the logo. Only revealing it fades. */
    transition: none;
  }
  .rail .collapse:hover,
  .rail .collapse:focus-visible {
    opacity: 1;
    color: var(--text);
    transition:
      opacity var(--dur-micro),
      color var(--dur-micro);
  }
  .rail .top:has(.collapse:hover, .collapse:focus-visible) .wordmark {
    opacity: 0;
  }
  /* Hover-expanded rail: wider than its grid track, so it overlays the page.
     It stops at the player bar (like the floating queue) instead of covering
     the bar's left end. The rail itself widens from its 64px (app.css) to
     full width; its contents are laid out once at the full width and clipped
     by the moving edge (the shell's overflow: hidden), so only the shell's
     own box changes per frame and labels never wrap mid-glide. */
  .sidebar.peek {
    position: relative;
    z-index: 15;
    width: var(--sidebar-expanded-width);
    height: calc(100% - var(--player-height));
    align-self: start;
    background: var(--panel-fill, var(--surface-chrome));
    backdrop-filter: var(--panel-glass, blur(var(--glass-blur)));
    box-shadow: 12px 0 32px rgba(0, 0, 0, 0.45);
    animation: peek-in var(--dur-state) var(--ease-enter);
  }
  .sidebar.peek.closing {
    animation: peek-out 140ms var(--ease-exit) forwards;
  }
  .sidebar.peek .scroll {
    /* The stretched width of an expanded sidebar's scroll area (less the
       shell's 1px border), held while the shell is narrower. */
    width: calc(var(--sidebar-expanded-width) - 1px);
    padding-bottom: 12px;
  }
  @keyframes peek-in {
    from {
      width: 64px;
    }
  }
  @keyframes peek-out {
    to {
      width: 64px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .sidebar.peek,
    .sidebar.peek.closing {
      animation: none;
    }
  }
</style>
