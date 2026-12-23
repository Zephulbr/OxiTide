<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { appearance } from "../appearance.svelte";
  import type { OxitidePlaylist } from "../api";
  import type { CollectionTree } from "../collection.svelte";
  import { t, type MessageKey } from "../i18n.svelte";
  import {
    applySubsetOrder,
    arrangeOwn,
    createSidebarLayout,
    moveSection,
    ownShownAt,
    sectionRows,
    shownPages,
    OWN_SECTION,
    type SidebarLayout,
  } from "../sidebarLayout.svelte";
  import { pageCatalog } from "../sidebarPages";
  import type { SourceEntry } from "../sources.svelte";
  import Icon, { type IconName } from "../components/Icon.svelte";
  import Logo from "../components/Logo.svelte";
  import OwnArrange from "../components/OwnArrange.svelte";
  import SidebarArrange from "../components/SidebarArrange.svelte";
  import { createCues } from "./cues";
  import type { SketchProps, Target } from "./features";
  import WelcomeArt, { type WelcomeArtId } from "./WelcomeArt.svelte";

  /// The sidebar, for "Arrange your sidebar", "OxiTide playlists" and "Mixes" (`SketchMixes`): at its real place and size, with
  /// made-up contents. Arranging is the app's own (`SidebarArrange`) over a layout that is kept
  /// nowhere, so dragging, the eyes and Stacked or Switcher work without touching the real sidebar.
  let {
    feature,
    cue,
    onstep,
    onpoint,
    onacted,
    mixes,
  }: SketchProps & {
    feature: "sidebar" | "playlists" | "mixes";
    /// Local's Mixes page: whether it is open, the mix kept as a playlist, and a click on its row.
    mixes?: { open: boolean; kept: { name: MessageKey; decade?: string; count: number } | null; onopen: () => void };
  } = $props();

  const CAPS = { search: true, library: true, favorites: true, lyrics: true, artwork: true, tag_editing: false };
  const SOURCES: readonly SourceEntry[] = [
    { key: "tidal", kind: "tidal", name: "TIDAL", state: "ready", caps: CAPS },
    { key: "local", kind: "local", name: "Local", state: "ready", caps: CAPS },
  ];
  /// TIDAL's playlist tree stays out of the sketch: it says it could not load, so its line does not show.
  const NO_TREE = { root: [], error: "none" } as unknown as CollectionTree;
  const SHARED: readonly { icon: IconName; label: MessageKey }[] = [
    { icon: "home", label: "route.home" },
    { icon: "search", label: "route.explore" },
    { icon: "history", label: "route.history" },
    { icon: "settings", label: "route.settings" },
  ];

  interface SketchPlaylist {
    id: string;
    name: MessageKey;
    /// For a decade's mix, whose name takes one.
    decade?: string;
    count: number;
    art: WelcomeArtId | null;
  }
  const PLAYLISTS: readonly SketchPlaylist[] = [
    { id: "p1", name: "welcome.sample.playlist1", count: 24, art: "overlap" },
    { id: "p2", name: "welcome.sample.playlist2", count: 41, art: "ripple" },
  ];
  const NEW_ID = "new";

  function fresh() {
    return createSidebarLayout({ getItem: () => null, setItem: () => {} });
  }

  let root = $state<HTMLElement | null>(null);
  let layout = $state.raw(fresh());
  /// Local first for "Mixes", so its pages are in sight.
  const local = untrack(() => feature === "mixes");
  let order = $state.raw<readonly string[]>(local ? ["local", "tidal"] : ["tidal", "local"]);
  let open = $state<string | null>(local ? "local" : "tidal");
  let arranging = $state(false);
  let playlists = $state.raw<readonly SketchPlaylist[]>(local ? PLAYLISTS.slice(0, 1) : PLAYLISTS);
  /// The section the user moved or hid last: the line goes to that one.
  let hand = "local";
  /// The dragged tracks are over the new playlist.
  let dropping = $state(false);
  /// Two tracks on their way into the playlist: where the pill starts and ends.
  let flight = $state.raw<{ from: [number, number]; to: [number, number] } | null>(null);

  const list = $derived(order.map((key) => SOURCES.find((entry) => entry.key === key)!));
  const shown = $derived(list.filter((entry) => !layout.prefs.hidden.includes(entry.key)));
  const ownAt = $derived(ownShownAt(order, layout.prefs.hidden, layout.prefs.ownAt));
  const switcher = $derived(layout.prefs.view === "switcher");
  const openEntry = $derived(shown.find((entry) => entry.key === open) ?? (switcher ? shown[0] : undefined));

  /// The playlists with their pins and line, as Arrange leaves them.
  const own = $derived(arrangeOwn(playlists, layout.prefs.own));
  const ownRows = $derived(
    arrangeOwn(
      playlists.map(
        ({ id, name, count }) =>
          ({ id, name: t(name), description: "", created_at: 0, updated_at: 0, count, covers: [] }) as unknown as OxitidePlaylist,
      ),
      layout.prefs.own,
    ),
  );
  /// The layout as Arrange's own controls change it: each of them is one of the page's steps.
  const byHand = $derived.by((): SidebarLayout => {
    const base = layout;
    return Object.assign(Object.create(base) as SidebarLayout, {
      setHidden(key: string, hidden: boolean) {
        base.setHidden(key, hidden);
        did(2, key);
      },
      setOwnHidden(hidden: boolean) {
        base.setOwnHidden(hidden);
        did(2, OWN_SECTION);
      },
      setView(view: Parameters<SidebarLayout["setView"]>[0]) {
        base.setView(view);
        did(3);
      },
    });
  });

  const nameOf = (entry: SourceEntry) => (entry.kind === "local" ? t("source.local") : entry.name);

  const cues = createCues(() => appearance.reducedMotion);
  onDestroy(cues.clear);

  const part = (selector: string, options: Omit<Target, "el"> = {}): Target => ({
    el: () => root?.querySelector(selector),
    ...options,
  });
  const PENCIL = part("[data-part=pencil]");
  const PLUS = part("[data-part=plus]", { arrival: "below" });
  const IMPORT = part("[data-part=import]");
  const NEW_ROW = part(`[data-list="${NEW_ID}"]`);
  const VIEW = part(".pick .segmented", { radius: 13 });
  const KEYS = part("[data-part=keys]", { radius: 13 });
  const section = (key: string) => `li:has([data-source-row="${key}"])`;

  function reset(options: { arranging?: boolean; moved?: boolean; ownHidden?: boolean; open?: string } = {}) {
    const next = fresh();
    order = ["tidal", "local"];
    if (options.moved) {
      const move = moveSection(order, next.prefs.ownAt, sectionRows(order, next.prefs.ownAt).indexOf("local"), 0);
      next.setOwnAt(move.ownAt);
      order = move.keys;
    }
    if (options.ownHidden) next.setOwnHidden(true);
    layout = next;
    open = options.open ?? "tidal";
    arranging = options.arranging ?? false;
    playlists = PLAYLISTS;
    dropping = false;
    flight = null;
  }

  /// Every row by what it is, so a change can glide each one from its old place to its new one.
  function rows(): Map<string, DOMRect> {
    const found = new Map<string, DOMRect>();
    for (const el of root?.querySelectorAll<HTMLElement>("[data-glide], [data-source-row]") ?? []) {
      found.set(el.dataset.glide ?? `row-${el.dataset.sourceRow}`, el.getBoundingClientRect());
    }
    return found;
  }

  /// Changes what the sketch shows; the rows it moves slide there, `lead` above the others. The line
  /// goes to `target`, measured where it comes to rest.
  async function change(run: () => void, target?: Target, lead?: string) {
    const before = rows();
    run();
    await tick();
    if (target) onpoint(target);
    if (appearance.reducedMotion) return;
    for (const [key, now] of rows()) {
      const was = before.get(key);
      const el = root?.querySelector<HTMLElement>(
        key.startsWith("row-") ? section(key.slice(4)) : `[data-glide="${key}"]`,
      );
      if (!el || typeof el.animate !== "function") continue;
      if (!was) {
        el.animate([{ opacity: 0, transform: "translateY(-10px)" }, { opacity: 1, transform: "none" }], {
          duration: 260,
          easing: "cubic-bezier(0.2, 0.7, 0.3, 1)",
        });
        continue;
      }
      const by = was.top - now.top;
      if (Math.abs(by) < 0.5) continue;
      const over = key === lead ? "2" : "0";
      el.animate(
        [{ transform: `translateY(${by}px)`, zIndex: over }, { transform: "none", zIndex: over }],
        { duration: key === lead ? 420 : 300, easing: "cubic-bezier(0.4, 0, 0.2, 1)" },
      );
    }
  }

  function moveTo(from: number, to: number) {
    if (from === to) return;
    const next = moveSection(order, layout.prefs.ownAt, from, to);
    layout.setOwnAt(next.ownAt);
    order = applySubsetOrder(order, order, next.keys);
  }

  function addPlaylist(count: number, art: WelcomeArtId | null) {
    playlists = [{ id: NEW_ID, name: "welcome.sample.playlistNew", count, art }, ...PLAYLISTS];
  }

  /// The drag from the page into the new playlist, with the app's own pill under the pointer.
  function fly() {
    const row = root?.querySelector(`[data-list="${NEW_ID}"]`)?.getBoundingClientRect();
    const frame = root?.getBoundingClientRect();
    const land = () => {
      dropping = false;
      flight = null;
      void change(() => addPlaylist(2, "peaks"), NEW_ROW);
    };
    if (!row || !frame || appearance.reducedMotion) {
      land();
      return;
    }
    const to: [number, number] = [row.left - frame.left + 118, row.top - frame.top + 22];
    flight = { from: [430, to[1] + 170], to };
    cues.after(900, () => (dropping = true));
    cues.after(1480, land);
  }

  // A kept mix comes in at the top, as a new playlist does.
  $effect(() => {
    const kept = mixes?.kept ?? null;
    untrack(() => {
      if (!local || (kept !== null) === playlists.some((entry) => entry.id === NEW_ID)) return;
      const rest = PLAYLISTS.slice(0, 1);
      void change(() => (playlists = kept ? [{ id: NEW_ID, art: "ripple", ...kept }, ...rest] : rest));
    });
  });

  const ACTS: Record<typeof feature, readonly ((act: boolean) => void)[]> = {
    // `SketchMixes` acts these out.
    mixes: [],
    sidebar: [
      () => void change(() => reset(), PENCIL),
      (act) => {
        if (act) hand = "local";
        const row = part(`${section(hand)} .source-row`);
        if (!act) {
          onpoint(row);
          return;
        }
        void change(() => reset({ arranging: true }), row);
        cues.after(620, () => void change(() => moveTo(2, 0), row, "row-local"));
      },
      (act) => {
        if (act) hand = OWN_SECTION;
        const eye = part(`${section(hand)} .eye`);
        if (!act) {
          onpoint(eye);
          return;
        }
        void change(() => reset({ arranging: true, moved: true }), eye);
        cues.after(620, () => layout.setOwnHidden(true));
      },
      (act) => {
        if (!act) {
          onpoint(arranging ? VIEW : KEYS);
          return;
        }
        void change(() => reset({ arranging: true, moved: true, ownHidden: true, open: "local" }), VIEW);
        cues.after(620, () => void change(() => layout.setView("switcher"), VIEW));
        cues.after(1700, () => void change(() => (arranging = false), KEYS));
      },
    ],
    playlists: [
      (act) => {
        if (!act) {
          void change(() => addPlaylist(0, null), PLUS);
          return;
        }
        void change(() => reset(), PLUS);
        cues.after(700, () => void change(() => addPlaylist(0, null), PLUS));
      },
      () => {
        void change(() => {
          reset();
          addPlaylist(0, null);
        }, NEW_ROW);
        cues.after(150, fly);
      },
      () =>
        void change(() => {
          reset();
          addPlaylist(2, "peaks");
        }, IMPORT),
    ],
  };

  $effect(() => {
    const { step, act } = cue;
    untrack(() => {
      takeOver();
      const run = ACTS[feature][step];
      if (!run) return;
      run(act);
      if (act) cues.whenDone(onacted);
    });
  });

  /// The user takes over: whatever was being acted out stops where it is.
  function takeOver() {
    cues.clear();
    flight = null;
    dropping = false;
  }

  /// The user did one of this page's steps by hand, to `key`'s section: that step lights.
  function did(step: number, key = hand) {
    if (feature !== "sidebar") return;
    hand = key;
    void tick().then(() => onstep(step));
  }

  function startArranging() {
    takeOver();
    void change(() => (arranging = true)).then(() => did(1, "local"));
  }

  function stopArranging() {
    takeOver();
    void change(() => (arranging = false)).then(() => {
      if (switcher) did(3);
    });
  }

  function moveByHand(from: number, to: number) {
    const key = sectionRows(order, layout.prefs.ownAt)[from];
    moveTo(from, to);
    did(1, key);
  }

  /// The plus and the import button: on the playlists' page they are its own steps.
  function doStep(step: number) {
    takeOver();
    if (feature === "playlists") onstep(step);
  }

  function openSource(key: string) {
    takeOver();
    void change(() => (open = !switcher && open === key ? null : key));
  }
</script>

{#snippet ownSection(above: boolean, below: boolean)}
  {#if above}<div class="divider"></div>{/if}
  <div class="playlist-head">
    <span>{t("nav.oxitidePlaylists")}</span>
    <button class="mini" data-part="plus" title={t("picker.newPlaylist")} aria-label={t("picker.newPlaylist")} onclick={() => doStep(0)}>
      <Icon name="plus" size={16} />
    </button>
    <button class="mini" data-part="import" title={t("m3u8.import")} aria-label={t("m3u8.import")} onclick={() => doStep(2)}>
      <Icon name="download" size={16} />
    </button>
  </div>
  {#each own.order.slice(0, own.split) as playlist (playlist.id)}
    <div class="row" class:drop={dropping && playlist.id === NEW_ID} data-list={playlist.id} data-glide="list-{playlist.id}">
      <span class="thumb" class:well={playlist.art === null}>
        {#if playlist.art}<WelcomeArt id={playlist.art} />{:else}<Icon name="list-music" size={18} />{/if}
      </span>
      <span class="text">
        <span class="label">{t(playlist.name, playlist.decade ? { decade: playlist.decade } : undefined)}</span>
        <span class="count tnum">{t("common.trackCount", { count: playlist.count })}</span>
      </span>
    </div>
  {/each}
  {#if below}<div class="divider"></div>{/if}
{/snippet}

{#snippet pages(entry: SourceEntry)}
  {@const catalog = pageCatalog(entry.kind)}
  {#if catalog}
    {#each shownPages(layout.pages(entry.key, entry.kind)) as key (key)}
      {#if mixes && key === "local-mixes"}
        <button class="nav-item" class:open={mixes.open} aria-current={mixes.open ? "page" : undefined} data-part="mixes" onclick={mixes.onopen}><Icon name={catalog.pages[key].icon} size={20} /><span class="label">{catalog.pages[key].label}</span></button>
      {:else}
        <div class="nav-item"><Icon name={catalog.pages[key].icon} size={20} /><span class="label">{catalog.pages[key].label}</span></div>
      {/if}
    {/each}
  {/if}
{/snippet}

<div class="sketch-sidebar" bind:this={root} role="group" aria-label={t("welcome.practice")}>
  <div class="scroll">
    <div class="top">
      <span class="wordmark"><Logo size={28} />OxiTide</span>
      <span class="top-icon off"><Icon name="chevron-left" size={18} /></span>
      <span class="top-icon off"><Icon name="chevron-right" size={18} /></span>
      <span class="top-icon"><Icon name="panel-left-close" size={18} /></span>
    </div>
    <div class="shared" class:resting={arranging}>
      {#each SHARED as page (page.icon)}
        <div class="nav-item"><Icon name={page.icon} size={20} /><span class="label">{t(page.label)}</span></div>
      {/each}
    </div>
    {#if arranging}
      <div class="arrange-bar">
        <span class="arrange-title">{t("nav.arrange.title")}</span>
        <button class="mini" title={t("nav.collection.reset")} aria-label={t("nav.arrange.resetLabel")} onclick={() => { takeOver(); void change(() => reset({ arranging: true })); }}>
          <Icon name="undo-2" size={16} />
        </button>
        <button class="mini done" title={t("common.done")} aria-label={t("nav.arrange.doneLabel")} onclick={stopArranging}>
          <Icon name="check" size={16} />
        </button>
      </div>
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div onpointerdowncapture={takeOver}>
        <SidebarArrange
          {list}
          hidden={layout.prefs.hidden}
          view={layout.prefs.view}
          layout={byHand}
          initialOpen={null}
          nowSource={null}
          collection={NO_TREE}
          onMoveSection={moveByHand}
        >
          {#snippet ownBody()}<OwnArrange arranged={ownRows} {layout} playingFrom={null} />{/snippet}
        </SidebarArrange>
      </div>
    {:else}
      <div class="own-rule">
        <span class="rule-line"></span>
        <button class="mini pencil" data-part="pencil" title={t("nav.arrange.title")} aria-label={t("nav.arrange.title")} onclick={startArranging}>
          <Icon name="pencil" size={14} />
        </button>
      </div>
      {#if switcher}
        {#if !layout.prefs.ownHidden && ownAt === 0}{@render ownSection(false, true)}{/if}
        <div class="track" data-part="keys">
          {#each shown as entry (entry.key)}
            <button class="key" class:open={entry === openEntry} aria-pressed={entry === openEntry} onclick={() => openSource(entry.key)}>
              <span class="key-name">{nameOf(entry)}</span>
              <Icon name={pageCatalog(entry.kind)?.icon ?? "music"} size={20} />
            </button>
          {/each}
        </div>
        {#if openEntry}{@render pages(openEntry)}{/if}
        {#if !layout.prefs.ownHidden && ownAt > 0}{@render ownSection(true, false)}{/if}
      {:else}
        {#each shown as entry, i (entry.key)}
          {#if !layout.prefs.ownHidden && i === ownAt}{@render ownSection(i > 0, true)}{/if}
          <button class="source-head" class:open={entry === openEntry} data-glide="source-{entry.key}" aria-expanded={entry === openEntry} onclick={() => openSource(entry.key)}>
            <span class="slot-icon"><Icon name={pageCatalog(entry.kind)?.icon ?? "music"} size={18} /></span>
            <span class="source-name">{nameOf(entry)}</span>
          </button>
          {#if entry === openEntry}{@render pages(entry)}{/if}
        {/each}
        {#if !layout.prefs.ownHidden && ownAt >= shown.length}{@render ownSection(shown.length > 0, false)}{/if}
      {/if}
    {/if}
  </div>
  {#if flight}
    <!-- The app's drag pill (DragGhost). -->
    <div
      class="ghost"
      aria-hidden="true"
      style:--from="translate({flight.from[0]}px, {flight.from[1]}px)"
      style:--to="translate({flight.to[0]}px, {flight.to[1]}px)"
    >
      <span class="covers"><span><WelcomeArt id="peaks" /></span><span><WelcomeArt id="stripes" /></span></span>
      <span class="text">
        <span class="label">{t("common.trackCount", { count: 2 })}</span>
        <span class="hint">{t("playlist.drop.addTo", { playlist: t("welcome.sample.playlistNew") })}</span>
      </span>
    </div>
  {/if}
</div>

<style>
  /* The sidebar's own measures (Sidebar, SourceNav and TreeRow), at the window's left edge. */
  .sketch-sidebar {
    position: absolute;
    inset: 0 auto 0 0;
    width: var(--sidebar-expanded-width);
    border-right: 1px solid var(--line);
    background: var(--surface-chrome);
    font-size: 15px;
    animation: sketch-in-left 380ms var(--ease-enter) backwards;
  }
  @keyframes sketch-in-left {
    from {
      opacity: 0;
      transform: translateX(-28px);
    }
  }
  .scroll {
    display: flex;
    flex-direction: column;
    gap: 2px;
    height: 100%;
    padding: 12px 12px 0;
    overflow: hidden auto;
    scrollbar-width: none;
    mask-image: linear-gradient(#000 calc(100% - 60px), transparent);
  }
  .scroll > :global(*) {
    flex: none;
  }
  .top {
    display: flex;
    align-items: center;
    height: 28px;
    margin-bottom: 20px;
  }
  .wordmark {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 9px;
    padding-left: 6px;
    font-family: "Manrope", var(--font-ui);
    font-size: 21px;
    font-weight: 800;
    letter-spacing: 0.01em;
  }
  .top-icon {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    color: var(--text);
  }
  .top-icon.off {
    opacity: 0.38;
  }
  .shared {
    display: flex;
    flex-direction: column;
    gap: 2px;
    transition: opacity var(--dur-state) var(--ease-enter);
  }
  .shared.resting {
    opacity: 0.38;
  }
  .nav-item,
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
  button.nav-item:hover,
  .nav-item.open {
    background: var(--surface-2);
    color: var(--text);
  }
  .nav-item :global(svg) {
    flex: none;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .source-head:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .source-head.open {
    color: var(--text);
  }
  .slot-icon {
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
  }
  .source-name,
  .key-name {
    font-size: 11.5px;
    font-weight: 800;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    white-space: nowrap;
  }
  .own-rule {
    position: relative;
    display: flex;
    align-items: center;
    height: 17px;
    margin: 0 4px;
  }
  .rule-line {
    flex: 1;
    height: 1px;
    margin-right: 30px;
    background: var(--line);
  }
  .mini {
    display: grid;
    flex: none;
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
  .pencil {
    position: absolute;
    top: -3px;
    right: 1px;
  }
  .divider {
    height: 1px;
    margin: 8px 4px;
    background: var(--line);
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
  .playlist-head > span {
    flex: 1;
    min-width: 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 7px;
    border-radius: var(--radius-control);
  }
  .row.drop {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .thumb {
    position: relative;
    flex: none;
    width: 44px;
    height: 44px;
    overflow: hidden;
    border-radius: 6px;
  }
  .thumb::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: var(--shadow-raised);
  }
  .thumb.well {
    display: grid;
    place-items: center;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
    color: var(--text-muted);
  }
  .thumb.well::after {
    display: none;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.3;
  }
  .text .label {
    color: var(--text);
    font-size: 14.5px;
    font-weight: 550;
  }
  .count {
    color: var(--text-muted);
    font-size: 12px;
  }
  .arrange-bar {
    display: flex;
    align-items: center;
    gap: 2px;
    margin: 4px 0 2px;
    padding: 5px 5px 5px 10px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 24%, transparent);
    font-size: 13px;
    font-weight: 700;
  }
  .arrange-title {
    flex: 1;
    min-width: 0;
  }
  .track {
    display: flex;
    gap: 2px;
    margin-bottom: 4px;
    padding: 2px 3px 4px;
    border-radius: 11px;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .key {
    display: grid;
    flex: 1;
    place-items: center;
    align-content: center;
    gap: 2px;
    height: 48px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    line-height: 12px;
  }
  .key .key-name {
    font-size: 12px;
    letter-spacing: 0.08em;
  }
  .key.open {
    background:
      linear-gradient(color-mix(in srgb, var(--accent) 16%, transparent), color-mix(in srgb, var(--accent) 16%, transparent)),
      var(--surface-raised);
    box-shadow: var(--shadow-raised);
    color: var(--text);
  }
  .ghost {
    --ghost-fill: color-mix(in srgb, var(--accent) 8%, var(--bg));
    position: absolute;
    top: 0;
    left: 0;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 14px 5px 5px;
    border: 1px solid transparent;
    border-radius: 10px;
    background:
      linear-gradient(var(--ghost-fill), var(--ghost-fill)) padding-box,
      var(--edge-lit) border-box;
    box-shadow: var(--shadow-glass);
    white-space: nowrap;
    pointer-events: none;
    animation: fly 1500ms var(--ease-in-out) both;
  }
  @keyframes fly {
    0% {
      opacity: 0;
      transform: var(--from) scale(0.94);
    }
    16% {
      opacity: 1;
      transform: var(--from);
    }
    82% {
      opacity: 1;
      transform: var(--to);
    }
    100% {
      opacity: 0;
      transform: var(--to) scale(0.94);
    }
  }
  .covers {
    position: relative;
    width: 42px;
    height: 38px;
  }
  .covers > span {
    position: absolute;
    width: 32px;
    height: 32px;
    overflow: hidden;
    border-radius: 5px;
  }
  .covers > span:first-child {
    top: 0;
    left: 8px;
    opacity: 0.75;
  }
  .covers > span:last-child {
    top: 5px;
    left: 0;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.5);
  }
  .ghost .label {
    font-size: 13px;
    font-weight: 600;
  }
  .hint {
    color: var(--accent);
    font-size: 12px;
  }
  @media (prefers-reduced-motion: reduce) {
    .sketch-sidebar {
      animation: none;
    }
  }
  @media (forced-colors: active) {
    .key.open,
    .row.drop {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
