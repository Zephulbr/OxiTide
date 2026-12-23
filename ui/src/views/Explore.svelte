<script lang="ts">
  import { untrack } from "svelte";
  import { api, type HistoryEntry, type PageItem, type PageSection, type SearchKind } from "../lib/api";
  import Carousel from "../lib/components/Carousel.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import SearchResultsView from "../lib/components/SearchResultsView.svelte";
  import SearchTopView from "../lib/components/SearchTopView.svelte";
  import ScopeLight from "../lib/components/ScopeLight.svelte";
  import SearchScopeSwitch from "../lib/components/SearchScopeSwitch.svelte";
  import SourceNotice from "../lib/components/SourceNotice.svelte";
  import SourcePanel from "../lib/components/SourcePanel.svelte";
  import { buildNewToYou, topArtistNames, type NewArtist } from "../lib/exploreSuggest";
  import { cardRowFromPageItem, type CardRow } from "../lib/cardRows";
  import { tidalDtoRef } from "../lib/refs";
  import { splitQuickLinks, withoutVideoLinks } from "../lib/pageLinks";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon, { type IconName } from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import PageSections from "../lib/components/PageSections.svelte";
  import { libraryErrorMessage, openLocalSetup } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import SearchField from "../lib/components/SearchField.svelte";
  import { createSearch } from "../lib/search.svelte";
  import { lastSearch } from "../lib/lastSearch";
  import { searchHistory } from "../lib/searchHistory.svelte";
  import { RecentOffer } from "../lib/recentOffer.svelte";
  import { createSearchPages } from "../lib/searchPages.svelte";
  import { playSearchFrom } from "../lib/searchPlay";
  import { sourceBlock, sourceKinds, tidalBlock, type BlockKind } from "../lib/searchBlocks";
  import { kindsWithResults, searchCorrecting } from "../lib/searchResults";
  import { canAnswer, searchSources, sourceLabel, sourceNotice, type PanelData } from "../lib/searchTabs";
  import { ALL, inScope, resolveScope, scopeOptions, scopePlaceholder, searchScope, sourceIcon, stepScope } from "../lib/searchScope.svelte";
  import { createSourceSearch, SOURCE_SEARCH_LIMIT } from "../lib/sourceSearch.svelte";
  import { sources, type SourceEntry } from "../lib/sources.svelte";
  import { fetchShared, load as loadCached, peek } from "../lib/viewCache";
  import type { Favorites } from "../lib/favorites.svelte";
  import type { Nav, Route } from "../lib/nav.svelte";
  import type { PlaylistActions } from "../lib/playlists.svelte";
  import type { Player } from "../lib/player.svelte";
  import type { TrackRow } from "../lib/rows";
  import type { Toasts } from "../lib/toasts.svelte";
  import { t, tSplit, type MessageKey } from "../lib/i18n.svelte";

  let {
    nav,
    player,
    favorites,
    playlistActions,
    toasts,
  }: {
    nav: Nav;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    toasts: Toasts;
  } = $props();

  /// Searches go through the page cache, so Back to a search shows its
  /// results on the first frame instead of searching again. A typo that only
  /// finds its top hit searches again under the top hit's name
  /// (`searchCorrecting`); the entry keeps the query its results answer.
  const searchSource = (query: string) => ({
    key: `search:${query}`,
    fetch: () => searchCorrecting(api.search, query),
  });
  /// One source's answer for a query, through the page cache. Its keys have
  /// their own prefix, so the TIDAL search's keys stay as they were.
  const sourceAnswer = (source: string, query: string) => ({
    key: `source-search:${source}:${query}`,
    fetch: () => api.searchSource(source, query, SOURCE_SEARCH_LIMIT),
  });

  /// The search scope (UP-D1): All or one source. The route's, else the one picked
  /// last. Only the sources in scope are asked. Declared before the searches:
  /// applying the route below runs one at once.
  let scope = $state(untrack(() => (nav.route.name === "explore" ? nav.route.scope : undefined) ?? searchScope.value));
  /// The scope in force: a scope whose source stopped searching is All meanwhile,
  /// and with one source that searches it is that source.
  const activeScope = $derived(resolveScope(sources.list, scope));
  /// The same, read fresh: the searches' callbacks can run after the page has
  /// gone (a debounce that fires late), when its deriveds are inert.
  const scopeNow = () => resolveScope(sources.list, scope);

  /// TIDAL's search asks TIDAL only while TIDAL is in scope and can answer
  /// (V2-D36). A search it skipped is asked again once both hold.
  let tidalWaiting = false;
  const search = createSearch(async (query) => {
    if (!inScope(scopeNow(), "tidal")) {
      tidalWaiting = true;
      throw new Error("TIDAL is not in the search scope");
    }
    if (!canAnswer(sources.get("tidal"))) {
      tidalWaiting = true;
      throw new Error("TIDAL cannot answer right now");
    }
    return (await fetchShared(searchSource(query))).results;
  });
  /// The other sources' answers for the same typed text. Each source settles on
  /// its own (`sourceSearch.svelte.ts`), so a slow TIDAL never holds them up.
  const sourceSearch = createSourceSearch({
    fetch: (source, query) => fetchShared(sourceAnswer(source, query)),
    peek: (source, query) => peek(sourceAnswer(source, query)),
    sources: () =>
      searchSources(sources.list)
        .filter((entry) => entry.key !== "tidal" && inScope(scopeNow(), entry.key) && canAnswer(entry))
        .map((entry) => entry.key),
  });
  /// Leaving the page drops a pending run, so it never asks for a query nobody
  /// is looking at any more.
  $effect(() => () => sourceSearch.dispose());
  /// The query the results on screen answer: the typed one, or its correction.
  const answered = $derived.by(() => {
    const typed = search.settledQuery;
    if (!search.results || !typed) return typed;
    return peek(searchSource(typed))?.query ?? typed;
  });
  const corrected = $derived(answered !== search.settledQuery ? answered : null);
  const history = searchHistory();

  /// The results' type filter: "all" is the overview (top result, tracks,
  /// rows); a type shows it alone, paged. It survives a new query, like a
  /// tab, and resets when the search is cleared. It belongs to TIDAL's tab.
  let kind = $state<SearchKind | "all">("all");
  /// A source tab's type filter: the same rules as `kind`, for the other sources.
  let sourceKind = $state<BlockKind>("all");
  const pages = createSearchPages((query, type, offset) => api.searchType(query, type, offset));
  const KIND_LABELS: Record<SearchKind | "all", MessageKey> = {
    all: "search.kind.all",
    tracks: "route.tracks",
    albums: "route.albums",
    artists: "route.profiles",
    playlists: "route.playlists",
  };
  const kinds = $derived(search.results ? kindsWithResults(search.results) : []);
  /// A type the current results lack falls back to the overview.
  const shownKind = $derived(kind !== "all" && kinds.includes(kind) ? kind : "all");

  $effect(() => {
    // Paging (type chips, Load more) asks for the corrected query's pages.
    const results = search.results;
    const query = answered;
    if (results) untrack(() => pages.seed(results, query));
  });

  /// The search in the route (`q`, `kind`, `scope`) and the one on screen follow
  /// each other: a settled search, a chip or a scope pick writes the route in
  /// place (no new history entry per keystroke), and a route that differs from
  /// what was last written (mount, Back, the sidebar's plain Explore) is applied.
  /// A route with no scope starts on the one picked last.
  let written: string | null = null;
  /// Bumped when a route with no query reopens the last search, so the route
  /// is written even when the search on screen is already that one.
  let reopened = $state(0);
  const routeKey =(q: string, k: SearchKind | "all", s: string) => `${q}\n${k}\n${s}`;

  function applyRoute(route: Route) {
    if (route.name !== "explore") return;
    written = routeKey(route.q?.trim() ?? "", route.kind ?? "all", route.scope ?? "");
    // A route with no query (the sidebar's Explore, Ctrl+F) opens this session's
    // last search; the effect below then writes its query into the route.
    const shown = route.q?.trim() ? route : (lastSearch.get() ?? route);
    if (shown !== route) reopened++;
    const q = shown.q?.trim() ?? "";
    const k = shown.kind ?? "all";
    if (q) lastSearch.remember(shown);
    kind = k;
    scope = shown.scope ?? searchScope.value;
    if (!q) {
      search.reset();
      sourceSearch.reset();
      return;
    }
    if (!(q === search.settledQuery && search.results)) {
      const cached = peek(searchSource(q));
      if (cached) search.restore(q, cached.results);
      else {
        search.setQuery(q);
        search.runNow();
      }
    }
    if (sourceSearch.answered !== q) sourceSearch.restore(q);
  }

  // At once, so a restored search is on the first frame (and the scroll
  // position Back restores has its results to land on).
  applyRoute(untrack(() => nav.route));

  $effect(() => {
    const route = nav.route;
    untrack(() => {
      if (route.name !== "explore") return;
      const key = routeKey(route.q?.trim() ?? "", route.kind ?? "all", route.scope ?? "");
      if (key !== written) applyRoute(route);
    });
  });

  $effect(() => {
    const s = scope;
    void reopened;
    // Mid-search the old route stands; it moves once the results land.
    if (search.loading) return;
    const q = search.query.trim() ? search.settledQuery : "";
    const k = q ? kind : "all";
    untrack(() => {
      const key = routeKey(q, k, q ? s : "");
      if (key === written || nav.route.name !== "explore") return;
      written = key;
      const route: Extract<Route, { name: "explore" }> = q
        ? k === "all"
          ? { name: "explore", q, scope: s }
          : { name: "explore", q, kind: k, scope: s }
        : { name: "explore" };
      if (q) lastSearch.remember(route);
      else lastSearch.forget();
      nav.replace(route);
    });
  });

  /// The sources that search, in the source list's order, and the switch's
  /// options: All, then each of them (none while only one searches).
  const tabSources = $derived(searchSources(sources.list));
  const options = $derived(scopeOptions(sources.list));
  /// The picked option: its colour lights the field, and its mark replaces the
  /// magnifier (All keeps the magnifier).
  const picked = $derived(options.find((option) => option.value === activeScope));
  const fieldIcon = $derived(picked && picked.value !== ALL ? picked.icon : "search");
  const fieldTone = $derived(picked && picked.value !== ALL ? picked.tone : undefined);
  const sourcesLoaded = $derived(sources.list.length > 0);
  const placeholder = $derived(scopePlaceholder(sources.list, scope));

  /// Alias kept for the panels below: the scope on screen.
  const activeTab = $derived(activeScope);

  /// A pick on the switch (or a Top block's See all): remembered for the next
  /// search, and written into this search's route.
  function pick(key: string) {
    scope = key;
    searchScope.pick(key);
  }

  // The scope keys (Ctrl+Tab, Ctrl+Shift+Tab by default; UP-D2) move this page's scope.
  $effect(() =>
    searchScope.attach((step) => {
      const next = stepScope(sources.list, scopeNow(), step);
      if (next !== null) pick(next);
    }),
  );

  /// Opens a source's tab on a type: a Top block's See all, or a type's.
  function openTab(key: string, next: BlockKind) {
    if (key === "tidal") kind = next;
    else sourceKind = next;
    pick(key);
  }

  /// A type chip on the tab on screen.
  function pickKind(option: SearchKind | "all") {
    if (activeTab === "tidal") kind = option;
    else sourceKind = option === "tracks" || option === "albums" || option === "artists" ? option : "all";
  }

  const tidalEntry = $derived(sources.get("tidal"));
  const tidalNotice = $derived(tidalEntry ? sourceNotice(tidalEntry) : null);
  const tidalName = $derived(tidalEntry ? sourceLabel(tidalEntry) : "TIDAL");
  /// TIDAL's tab data: its own answer, converted for the Top block.
  const tidalPanel = $derived<PanelData>({
    notice: tidalNotice,
    block: search.results ? tidalBlock(search.results) : null,
    busy: search.loading,
    error: search.results ? "" : search.error,
  });

  /// A source's state and its answer, as its tab or its Top block shows them.
  function panelOf(entry: SourceEntry): PanelData {
    const answer = sourceSearch.answer(entry.key);
    const hits = answer?.hits ?? null;
    return {
      notice: sourceNotice(entry),
      block: hits ? sourceBlock(hits) : null,
      busy: answer?.status === "loading",
      error: answer?.status === "failed" ? libraryErrorMessage(answer.error) : "",
    };
  }

  const topBlocks = $derived(
    tabSources.map((entry) => ({
      key: entry.key,
      label: sourceLabel(entry),
      icon: sourceIcon(entry),
      tone: entry.kind,
      data: entry.key === "tidal" ? tidalPanel : panelOf(entry),
    })),
  );

  /// The source scope on screen; null on All and on TIDAL's.
  const activeSource = $derived(
    activeTab === ALL || activeTab === "tidal" ? null : (tabSources.find((entry) => entry.key === activeTab) ?? null),
  );
  const activePanel = $derived(activeSource ? panelOf(activeSource) : null);
  const activeKinds = $derived<SearchKind[]>(
    activeSource ? sourceKinds(sourceSearch.answer(activeSource.key)?.hits ?? { tracks: [], albums: [], artists: [], genres: [] }) : [],
  );
  /// The type chips of the tab on screen, and the one filled.
  const chipKinds = $derived<SearchKind[]>(activeTab === "tidal" ? kinds : activeKinds);
  const shownSourceKind = $derived<BlockKind>(
    sourceKind !== "all" && activeKinds.some((listed) => listed === sourceKind) ? sourceKind : "all",
  );
  const shownTabKind = $derived<SearchKind | "all">(activeTab === "tidal" ? shownKind : shownSourceKind);
  /// Whether the tab on screen is asking, and whether it has rows to show meanwhile.
  const activeBusy = $derived(
    activeTab === "tidal"
      ? search.loading
      : activeSource
        ? (activePanel?.busy ?? false)
        : topBlocks.some((block) => block.data.busy),
  );
  const activeHasResults = $derived(
    activeTab === "tidal"
      ? search.results !== null
      : activeSource
        ? (activePanel?.block ?? null) !== null
        : topBlocks.some((block) => block.data.block !== null),
  );

  /// The sources in scope that can answer now, joined. A source that has just
  /// become able to answer, settled after it was still opening, or come into
  /// scope is asked for the query on screen when it has no answer or a failed one.
  const answerable = $derived(
    tabSources
      .filter((entry) => entry.key !== "tidal" && inScope(activeScope, entry.key) && canAnswer(entry))
      .map((entry) => entry.key)
      .join(","),
  );
  $effect(() => {
    const keys = answerable === "" ? [] : answerable.split(",");
    void sources.settled;
    untrack(() => {
      for (const key of keys) sourceSearch.refresh(key);
    });
  });

  /// TIDAL is asked once it can answer and is in scope; a search it skipped meanwhile
  /// runs then (through the page cache, so an answer it already has costs nothing).
  const tidalCanAnswer = $derived(canAnswer(tidalEntry) && inScope(activeScope, "tidal"));
  $effect(() => {
    if (!tidalCanAnswer) return;
    untrack(() => {
      if (!tidalWaiting) return;
      tidalWaiting = false;
      if (search.query.trim()) search.runNow();
    });
  });

  /// Plays a tab's or a block's tracks from the one clicked, or from the first.
  /// TIDAL's pass the content filter; a source's follow the Local rule (T31): a
  /// track whose drive is not connected is left out.
  function playFromTab(key: string, tracks: readonly TrackRow[], track: TrackRow | undefined, shuffle: boolean) {
    if (key === "tidal") {
      void playSearchFrom(tracks, track, answered, toasts, shuffle);
      return;
    }
    const start = track ? Math.max(0, tracks.indexOf(track)) : 0;
    const query = sourceSearch.answered;
    playLocalRows({ kind: "search", name: query, route: { name: "explore", q: query } }, tracks, start, toasts, shuffle);
  }

  function rowsOf(key: string): readonly TrackRow[] {
    return topBlocks.find((block) => block.key === key)?.data.block?.tracks ?? [];
  }

  function retryTab(key: string) {
    if (key === "tidal") search.retry();
    else sourceSearch.retry(key);
  }

  /// A source's own set-up action: Local's opens Settings → Sources at its folders.
  function setUpOf(key: string): (() => void) | undefined {
    return key === "local" ? () => openLocalSetup(nav) : undefined;
  }

  // Both parts read through the page cache (lib/viewCache.ts); the personal
  // one changes with each play, so it always revalidates in the background.
  const exploreSource = { key: "explore:rows", fetch: () => api.getExplore() };
  const personalSource = {
    key: "explore:personal",
    fetch: async () => {
      const listened = (await api.getHistoryPage(0, 200)).items;
      const fresh = await buildNewToYou(listened, api, (id) => favorites.hasArtist(tidalDtoRef(id))).catch(() => []);
      return { listened, newToYou: fresh };
    },
    freshMs: 0,
  };
  const cachedRows = peek(exploreSource);
  const cachedPersonal = peek(personalSource);

  let sections = $state<PageSection[]>(cachedRows ?? []);
  let exploreLoading = $state(cachedRows === undefined);
  let exploreError = $state("");

  async function loadExplore() {
    if (peek(exploreSource) === undefined) exploreLoading = true;
    exploreError = "";
    try {
      await loadCached(exploreSource, (rows) => (sections = rows));
    } catch (e) {
      exploreError = String(e);
    } finally {
      exploreLoading = false;
    }
  }

  /// Personal parts (chips, New to you) load on their own and stay hidden on
  /// failure or an empty history, like Home's shelves.
  let listened = $state<HistoryEntry[]>(cachedPersonal?.listened ?? []);
  let newToYou = $state<NewArtist[]>(cachedPersonal?.newToYou ?? []);

  async function loadPersonal() {
    try {
      await loadCached(personalSource, (value) => {
        listened = value.listened;
        newToYou = value.newToYou;
        personalSettled = true;
      });
    } catch {
      newToYou = [];
    } finally {
      personalSettled = true;
    }
  }

  /// The body (chips, New to you, TIDAL's rows) reveals in one go once the
  /// personal parts and the explore rows have settled, or after REVEAL_CAP_MS.
  /// They answer in any order, so shown on arrival New to you could land
  /// above rows already on screen and shove them down. The title and search
  /// field never wait.
  const REVEAL_CAP_MS = 2500;
  let personalSettled = $state(cachedPersonal !== undefined);
  let capped = $state(false);
  /// TIDAL's browse rows, New to you and the suggestion chips are TIDAL's: the page
  /// is every source's search, so with TIDAL signed out or off it is the search alone.
  const tidalBrowse = $derived(canAnswer(sources.get("tidal")));
  const ready = $derived(!tidalBrowse || (!exploreLoading && personalSettled) || capped);

  $effect(() => {
    if (!tidalBrowse) return;
    // Untracked: cached sources apply synchronously; their reads must not
    // make this mount effect re-run on its own writes.
    untrack(() => {
      loadExplore();
      void loadPersonal();
    });
    const timer = setTimeout(() => (capped = true), REVEAL_CAP_MS);
    return () => clearTimeout(timer);
  });

  /// Enough to fill the row under the search field; the row clips whatever
  /// does not fit (CSS), so the count is a ceiling, not a layout input.
  const CHIP_CAP = 16;

  /// Recent searches first, then top artists from history not already there.
  const chips = $derived.by(() => {
    const out: { value: string; recent: boolean }[] = [];
    const taken = new Set<string>();
    const add = (value: string, recent: boolean) => {
      const key = value.trim().toLowerCase();
      if (!key || taken.has(key) || out.length >= CHIP_CAP) return;
      taken.add(key);
      out.push({ value, recent });
    };
    for (const entry of history.entries.slice(0, 5)) add(entry, true);
    for (const name of topArtistNames(listened, CHIP_CAP)) add(name, false);
    return out;
  });
  /// With a scope lip, the recesses hold the recent searches before it and the
  /// suggestions (top artists) after it (owner, 2026-12-08); with no recent
  /// search yet, the suggestions split between the two.
  const recentChips = $derived(chips.filter((chip) => chip.recent));
  const suggested = $derived(chips.filter((chip) => !chip.recent));
  const half = $derived(Math.ceil(suggested.length / 2));
  const startChips = $derived(recentChips.length > 0 ? recentChips : suggested.slice(0, half));
  const endChips = $derived(recentChips.length > 0 ? suggested : suggested.slice(half));

  const newItems = $derived<PageItem[]>(
    newToYou.map(({ artist, seed }) => ({
      id: String(artist.id),
      title: artist.name,
      subtitle: `Like ${seed}`,
      item_type: "ARTIST",
      artwork: artist.picture ?? artist.cover_fallback ?? null,
    })),
  );

  /// Untitled link rows (New, Top, HiRes, …) sit under "New to you"; video
  /// links are dropped everywhere (OxiTide does not play videos).
  const arranged = $derived(splitQuickLinks(withoutVideoLinks(sections)));

  const newCards = $derived(newItems.map(cardRowFromPageItem));

  function open(card: CardRow): (() => void) | undefined {
    const route = card.route;
    return route ? () => nav.goto(route) : undefined;
  }

  const searching = $derived(search.query.trim().length > 0);
  const chipsReady = $derived(ready && tidalBrowse && chips.length > 0);
  const showChips = $derived(chipsReady && !searching);

  /// The recent searches the field offers while it has focus. With a scope lip
  /// the outline opens a pocket beside it (owner idea, 2026-12-08) instead of
  /// the field's dropdown, for as long as the field has focus, typing included.
  /// It opens with no recent search too (owner, 2026-12-19: after the recent
  /// searches were cleared the field stayed shut while active): the recesses'
  /// words stay put and the outline opens round them. The recent searches and
  /// their clear-all are listed only while there are some.
  const recent = new RecentOffer();
  const pocketOpen = $derived(options.length > 0 && recent.open);
  const pocketList = $derived(pocketOpen && history.entries.length > 0);

  /// A recent search or a suggestion picked from the recesses: searched as the
  /// field's own pick is (recorded, run at once, the pocket closed).
  function pickChip(value: string) {
    if (options.length > 0) {
      recent.pick(value);
      return;
    }
    history.record(value);
    runSearch(value);
  }
  /// The lip's size, which the outline's shape is drawn round. Its own content
  /// sets it (the keys and their labels), never the window, so the shape still
  /// follows the field's width in CSS alone.
  let lipWidth = $state(0);
  let lipHeight = $state(0);
  // The key the arrows are on stays in view in the pocket's row.
  $effect(() => {
    const index = recent.active;
    if (index < 0 || !pocketList) return;
    document.getElementById(`search-suggestion-${index}`)?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  });

  const noResults = $derived(
    search.results !== null &&
      search.results.tracks.items.length === 0 &&
      search.results.albums.items.length === 0 &&
      search.results.artists.items.length === 0 &&
      search.results.playlists.items.length === 0,
  );

  function onSearchInput(value: string) {
    search.setQuery(value);
    sourceSearch.setQuery(value);
    if (value.trim().length === 0) {
      kind = "all";
      sourceKind = "all";
    }
  }

  /// A submitted search (Enter, a recent search, a chip) runs at once,
  /// without the typing debounce. `setQuery` re-arms the debounce, so an
  /// unchanged query (plain Enter) skips it, or the search would run twice.
  function runSearch(value: string) {
    if (value !== search.query) {
      search.setQuery(value);
      sourceSearch.setQuery(value);
    }
    search.runNow();
    sourceSearch.runNow();
  }

</script>

{#snippet chipList(list: readonly { value: string; recent: boolean }[])}
  {#each list as chip (chip.value)}
    <!-- A recent search keeps its history mark; an artist is the name alone
         (owner, 2026-12-19: the person mark added nothing). -->
    <button
      type="button"
      class="chip"
      class:plain={!chip.recent}
      onclick={() => pickChip(chip.value)}
      title={chip.recent ? t("search.again", { query: chip.value }) : t("search.for", { query: chip.value })}
    >
      {#if chip.recent}<Icon name="history" size={13} />{/if}
      <span>{chip.value}</span>
    </button>
  {/each}
{/snippet}

<!-- A recess's words (owner pick "B, with icons", 2026-12-08): plain words, so
     they read apart from the round scope keys; recent searches open with the
     history mark, artists with none (owner, 2026-12-19: the person mark added
     nothing). A dot and its word wrap together, so a clipped row never ends on
     a dot. -->
{#snippet linkList(list: readonly { value: string; recent: boolean }[], mark: IconName | null)}
  {#if mark}<span class="mark" aria-hidden="true"><Icon name={mark} size={13} /></span>{/if}
  {#each list as chip, i (chip.value)}
    <span class="item">
      {#if i > 0}<span class="dot" aria-hidden="true">·</span>{/if}
      <button
        type="button"
        class="link"
        onmousedown={(event) => event.preventDefault()}
        onclick={() => pickChip(chip.value)}
        title={chip.recent ? t("search.again", { query: chip.value }) : t("search.for", { query: chip.value })}
      >{chip.value}</button>
    </span>
  {/each}
{/snippet}

<!-- Capped and centred, so a wide window doesn't pull the columns apart; the
     title, the browse rows and the results share the one edge. -->
<div class="explore">
<header class="page-head explore-head" class:searching>
<h2>{t("route.explore")}</h2>
<div class="search-block" class:scoped={options.length > 0}>
<div
  class="slab"
  class:open={pocketOpen}
  class:listing={pocketList}
  data-source-tone={fieldTone ?? ALL}
  style:--lip-w={lipWidth ? `${lipWidth}px` : undefined}
  style:--lip-h={lipHeight ? `${lipHeight}px` : undefined}
>
  <ScopeLight {options} value={activeScope} />
  {#if options.length > 0 && lipWidth && lipHeight}
    <!-- The field and its lip drawn as one outline (one CSS shape, so no line
         crosses the join and the translucent fill never doubles), as the shared
         well: the lit lip under it, its fill, the shade inside its top edge, and
         its line. -->
    <div class="outline" aria-hidden="true">
      <div class="lit-lip"><div></div></div>
      <div class="fill"></div>
      <div class="shade"><div><div></div></div></div>
      <div class="edge"></div>
    </div>
  {/if}
  <div class="field">
    <SearchField
      value={search.query}
      oninput={onSearchInput}
      onsearch={runSearch}
      busy={activeBusy && activeHasResults}
      icon={fieldIcon}
      tone={fieldTone}
      frame={options.length === 0}
      offer={options.length > 0 ? recent : undefined}
      {placeholder}
    />
  </div>
  {#if options.length > 0}
    <!-- Where the search looks (UP-D1): All, or one source, on a lip hanging from
         the field. Shown before anything is typed, so the first search already asks
         only what is picked. -->
    <div class="scope" bind:clientWidth={lipWidth} bind:clientHeight={lipHeight}>
      <SearchScopeSwitch value={activeScope} {options} label={t("search.tabs")} onchange={pick} />
    </div>
    {#if pocketList}
      <!-- The recent searches, in the pocket the outline opens beside the lip
           while the field has focus (while there are any). The field keeps
           focus and the keyboard; the list is its combobox's listbox. -->
      <div class="pocket">
        <span class="mark" aria-hidden="true"><Icon name="history" size={13} /></span>
        <div id="search-suggestions" class="recents" role="listbox" aria-label={t("search.recent")}>
          {#each recent.items as item, i (item)}
            <span class="item">
              {#if i > 0}<span class="dot" aria-hidden="true">·</span>{/if}
              <button
                id={`search-suggestion-${i}`}
                type="button"
                role="option"
                tabindex="-1"
                class="link"
                aria-selected={i === recent.active}
                class:active={i === recent.active}
                onmouseenter={() => recent.hover(i)}
                onmouseleave={() => recent.hover(-1)}
                onmousedown={(event) => event.preventDefault()}
                onclick={() => recent.pick(item)}
              >{item}</button>
            </span>
          {/each}
        </div>
        <button
          type="button"
          class="forget"
          aria-label={t("search.clearRecent")}
          title={t("search.clearRecent")}
          onmousedown={(event) => event.preventDefault()}
          onclick={() => recent.clear()}
        ><Icon name="x" size={14} /></button>
      </div>
    {/if}
    {#if chipsReady && (!searching || pocketOpen)}
      <!-- The suggestions tucked into the recesses either side of the lip: the
           recent searches before it, the suggested artists after it. Each side
           keeps the one row that fits (CSS); a narrow field puts them back in one
           row under the lip. While the pocket is open (typing included) they
           stay: the side before the lip hands over to the pocket's list when
           there are recent searches. -->
      <div class="chips tray" role="group" aria-label={t("search.suggestions")}>
        {#if startChips.length > 0}
          <div class="side start">
            {@render linkList(startChips, recentChips.length > 0 ? "history" : null)}
          </div>
        {/if}
        {#if endChips.length > 0}
          <div class="side end">{@render linkList(endChips, null)}</div>
        {/if}
      </div>
    {/if}
  {/if}
</div>
{#if showChips && options.length === 0}
  <div class="chips row" role="group" aria-label={t("search.suggestions")}>{@render chipList(chips)}</div>
{/if}
{#if searching && activeTab !== ALL && chipKinds.length > 1}
  <!-- The results' type filter, in the suggestion chips' place. -->
  <div class="chips row kinds" role="group" aria-label={t("search.showResults")}>
    {#each ["all", ...chipKinds] as const as option (option)}
      <button
        type="button"
        class="chip"
        aria-pressed={shownTabKind === option}
        onclick={() => pickKind(option)}
      >{t(KIND_LABELS[option])}</button>
    {/each}
  </div>
{/if}
{#if searching && activeTab === "tidal" && corrected && search.results}
  {@const [before, after] = tSplit("search.corrected", "query")}
  <p class="corrected" role="status">{before}<strong>{corrected}</strong>{after}</p>
{/if}
</div>
</header>

{#if searching}
  <div id="search-panel">
  {#if activeTab === ALL}
    {#if sourcesLoaded}
      <SearchTopView
        blocks={topBlocks}
        query={answered}
        onOpen={openTab}
        onPlay={(key, track, shuffle) => playFromTab(key, rowsOf(key), track, shuffle)}
        onRetry={retryTab}
        onSetUp={setUpOf}
        {nav}
        {player}
        {favorites}
        {playlistActions}
        {toasts}
      />
    {:else}
      <Loading label={t("search.searching")} />
    {/if}
  {:else if activeTab === "tidal"}
    {#if tidalNotice}
      <SourceNotice name={tidalName} notice={tidalNotice} />
    {:else if search.loading && !search.results && !search.error}
      <Loading label={t("search.searching")} />
    {:else if search.error}
      <ErrorState message={search.error} onRetry={() => search.retry()} />
    {:else if noResults}
      <EmptyState message={t("search.noResults", { query: search.settledQuery })} />
    {:else if search.results}
      <SearchResultsView
        results={search.results}
        query={answered}
        {pages}
        kind={shownKind}
        onKind={(next) => (kind = next)}
        {nav}
        {player}
        {favorites}
        {playlistActions}
        {toasts}
      />
    {/if}
  {:else if activeSource && activePanel}
    <SourcePanel
      name={sourceLabel(activeSource)}
      data={activePanel}
      query={sourceSearch.answered}
      kind={shownSourceKind}
      onKind={(next) => (sourceKind = next)}
      onPlay={(track, shuffle) => playFromTab(activeTab, activePanel.block?.tracks ?? [], track, shuffle)}
      onRetry={() => retryTab(activeTab)}
      onSetUp={setUpOf(activeTab)}
      {nav}
      {player}
      {favorites}
      {playlistActions}
      {toasts}
    />
  {/if}
  </div>
{:else if !ready}
  <div class="pending"><Loading /></div>
{:else if tidalBrowse}
  {#if newItems.length > 0}
    <section class="shelf reveal">
      <Carousel title={t("explore.newToYou")}>
        {#each newCards as card (card.id)}
          <MediaCard {card} variant="carousel" onclick={open(card)} />
        {/each}
      </Carousel>
    </section>
  {/if}
  {#if exploreLoading}
    <div class="pending"><Loading /></div>
  {:else if exploreError}
    <ErrorState message={exploreError} onRetry={loadExplore} />
  {:else if arranged.quick.length + arranged.rest.length === 0}
    <EmptyState message={t("explore.empty")} />
  {:else}
    <div class="reveal later">
      <PageSections sections={[...arranged.quick, ...arranged.rest]} {nav} {player} {toasts} source="explore" />
    </div>
  {/if}
{/if}
</div>

<style>
  .explore {
    max-width: 1680px;
    margin-inline: auto;
  }
  /* Explore's header is its search: the title keeps every page's h2 step,
     the field below it is the page's hero (spec 2026-10-16 Explore). */
  .explore-head {
    flex-direction: column;
    flex-wrap: nowrap;
    align-items: stretch;
    gap: 12px;
    margin-bottom: 26px;
  }
  /* Results open with their own headings' margin; the chips sit closer. */
  .explore-head.searching {
    margin-bottom: 4px;
  }
  /* The search is the page's centrepiece: centred, with its chips clipped to
     one row of the same width. */
  .search-block {
    container: search / inline-size;
    position: relative;
    isolation: isolate;
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: min(680px, 100%);
    margin-inline: auto;
  }
  /* The field, its lip and their light (ScopeLight, under everything in the
     block's stacking context). With a scope, a grid: the field across the
     first row; under it the fillet, the lip and the fillet, centred between
     two equal wings. Only the lip's keys and the pocket take a z-index. */
  .slab {
    --fill: var(--well-deep);
    --edge: var(--line);
    --fillet: 9px;
    --field-h: 48px;
    /* Where the recesses' marks start: under SearchField's icon (16px in, 16px wide). */
    --recess-pad: 17px;
    position: relative;
    display: grid;
    transition:
      --pocket-flat var(--dur-state) var(--ease-enter),
      --pocket-slide var(--dur-view) var(--ease-enter) calc(var(--dur-state) / 2);
  }
  .scoped .slab {
    grid-template-columns: minmax(0, 1fr) var(--fillet) auto var(--fillet) minmax(0, 1fr);
    grid-template-rows: auto var(--fillet) auto;
  }
  .field {
    position: relative;
    grid-area: 1 / 1 / 2 / -1;
  }
  /* The outline is the shared well (app.css `.search-input`, DESIGN §2.19;
     2026-12-18, owner): `--well-deep`, its shade, the line and the lit lip.
     Hover washes it with `--surface-1`, as the recipe does. Focus (owner pick,
     2026-12-08): the line becomes the well's 1.5px ring in the scope's colour
     (the muted text colour on All; it replaced an inward wash of it), and the
     light behind rises (ScopeLight). The outline is the focus ring, so the
     input draws none. */
  .slab:has(:global(.search-bar-input:hover)) {
    --fill: linear-gradient(var(--surface-1), var(--surface-1)), var(--well-deep);
  }
  .slab:has(:global(.search-bar-input:focus)) {
    --fill: var(--well-deep);
    --edge: color-mix(in srgb, var(--tone) 70%, transparent);
  }
  .slab:has(:global(.search-bar-input:focus)) .outline {
    --d: 1.5px;
  }
  /* The pocket (owner idea, 2026-12-08): while the field has focus (with or
     without recent searches, 2026-12-19), the lip's sides slide out to the
     field's (owner follow-up: both of them), then the steps they leave
     straighten into one line, so the recesses become part of the field: the
     recent searches (or the artists) left of the keys, the artists right of
     them. Closing runs it back. Two registered
     numbers (app.css) drive it, and every stage of them is a valid shape. */
  .slab.open {
    --pocket-slide: 1;
    --pocket-flat: 1;
    transition:
      --pocket-slide var(--dur-view) var(--ease-enter),
      --pocket-flat var(--dur-state) var(--ease-enter) calc(var(--dur-view) * 0.75);
  }
  @media (prefers-reduced-motion: reduce) {
    .slab,
    .slab.open {
      transition: none;
    }
  }
  /* The outline is one CSS shape (`shape()`), drawn four times: the lit lip (the
     shape 1px lower, less the shape itself), the fill, the shade (everything
     outside the shape 1px lower, blurred 1.5px like the recipe's 3px inset
     shadow, then clipped to the inside) and the line (the shape less the same
     shape `--d` in: 1px, the 1.5px ring while focused). Its corners: the field's (`--radius-control`), a 9px
     concave fillet each side of the lip, the lip's 16px foot. The lip's
     x-positions come from its width (`--lip-w`), rounded to whole pixels so
     the lines stay crisp, and its foot from its height (`--lip-h`, so a chip
     row the narrow layout puts under it stays outside); `--field-h` is
     SearchField's 48px. While the pocket opens, the lip's sides (`--eL`,
     `--eR`) slide out to 17px from the field's sides (where each fillet meets
     the field's corner) as the foot's corners ease from 16px to the field's,
     then the fillets and the corners narrow (`--k`) and the sides reach the
     field's. */
  .outline {
    --R: var(--radius-control);
    --H: var(--field-h);
    --d: 1px;
    --W: round(nearest, 100%, 1px);
    --B: calc(var(--H) + var(--lip-h));
    --lipL: round(nearest, 50% - var(--lip-w) / 2, 1px);
    --lipR: round(nearest, 50% + var(--lip-w) / 2, 1px);
    --k: calc(1 - var(--pocket-flat));
    /* The lip's sides, as distances from the field's own sides. */
    --dL: calc((var(--lipL) - var(--pocket-slide) * (var(--lipL) - var(--R) - var(--fillet))) * var(--k));
    --dR: calc(
      (var(--W) - var(--lipR) - var(--pocket-slide) * (var(--W) - var(--lipR) - var(--R) - var(--fillet))) *
        var(--k)
    );
    --eL: var(--dL);
    --eR: calc(var(--W) - var(--dR));
    --rc: calc(var(--R) * var(--k));
    --fk: calc(var(--fillet) * var(--k));
    /* The foot's corners: the lip's 16px at rest, the field's as it opens. */
    --rf: calc(16px - var(--pocket-slide) * (16px - var(--R)));
    /* The inner line's corner centres, never outside the line itself. */
    --cB: max(var(--rc), var(--d));
    --cF: max(var(--eL) - var(--fk), var(--d));
    --cBR: min(var(--W) - var(--rc), var(--W) - var(--d));
    --cFR: min(var(--eR) + var(--fk), var(--W) - var(--d));
    --shape:
      hline to calc(var(--W) - var(--R)),
      arc to var(--W) var(--R) of var(--R) cw,
      vline to calc(var(--H) - var(--R)),
      arc to calc(var(--W) - var(--rc)) var(--H) of var(--rc) var(--R) cw,
      hline to calc(var(--eR) + var(--fk)),
      arc to var(--eR) calc(var(--H) + var(--fillet)) of var(--fk) var(--fillet) ccw,
      vline to calc(var(--B) - var(--rf)),
      arc to calc(var(--eR) - var(--rf)) var(--B) of var(--rf) cw,
      hline to calc(var(--eL) + var(--rf)),
      arc to var(--eL) calc(var(--B) - var(--rf)) of var(--rf) cw,
      vline to calc(var(--H) + var(--fillet)),
      arc to calc(var(--eL) - var(--fk)) var(--H) of var(--fk) var(--fillet) ccw,
      hline to var(--rc),
      arc to 0 calc(var(--H) - var(--R)) of var(--rc) var(--R) cw,
      vline to var(--R),
      arc to var(--R) 0 of var(--R) cw,
      close;
    --inset:
      move to var(--R) var(--d),
      hline to calc(var(--W) - var(--R)),
      arc to calc(var(--W) - var(--d)) var(--R) of calc(var(--R) - var(--d)) cw,
      vline to calc(var(--H) - var(--R)),
      arc to var(--cBR) calc(var(--H) - var(--d)) of calc(var(--W) - var(--d) - var(--cBR)) calc(var(--R) - var(--d)) cw,
      hline to var(--cFR),
      arc to calc(var(--eR) - var(--d)) calc(var(--H) + var(--fillet)) of calc(var(--cFR) - var(--eR) + var(--d)) calc(var(--fillet) + var(--d)) ccw,
      vline to calc(var(--B) - var(--rf)),
      arc to calc(var(--eR) - var(--rf)) calc(var(--B) - var(--d)) of calc(var(--rf) - var(--d)) cw,
      hline to calc(var(--eL) + var(--rf)),
      arc to calc(var(--eL) + var(--d)) calc(var(--B) - var(--rf)) of calc(var(--rf) - var(--d)) cw,
      vline to calc(var(--H) + var(--fillet)),
      arc to var(--cF) calc(var(--H) - var(--d)) of calc(var(--eL) + var(--d) - var(--cF)) calc(var(--fillet) + var(--d)) ccw,
      hline to var(--cB),
      arc to var(--d) calc(var(--H) - var(--R)) of calc(var(--cB) - var(--d)) calc(var(--R) - var(--d)) cw,
      vline to var(--R),
      arc to var(--R) var(--d) of calc(var(--R) - var(--d)) cw,
      close;
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .outline div {
    position: absolute;
    inset: 0;
  }
  /* Everything but the shape, for the lip and the shade. Not `.lit`: that is
     app.css's global lit-edge panel, whose fill and edge gradient then filled
     the recesses either side of the lip. */
  .lit-lip,
  .shade > div > div {
    clip-path: shape(
      evenodd from -40px -40px,
      hline to calc(100% + 40px),
      vline to calc(100% + 40px),
      hline to -40px,
      close,
      move to var(--R) 0,
      var(--shape)
    );
  }
  .lit-lip > div {
    background: var(--lip);
    clip-path: shape(from var(--R) 0, var(--shape));
    transform: translateY(1px);
  }
  .fill {
    background: var(--fill);
    clip-path: shape(from var(--R) 0, var(--shape));
    transition: background var(--dur-state) var(--ease-enter);
  }
  .shade {
    clip-path: shape(from var(--R) 0, var(--shape));
  }
  .shade > div {
    filter: blur(1.5px);
  }
  /* The spread paints past the box (still inside the clip), so the shade also
     falls in from the field's top and sides. */
  .shade > div > div {
    background: var(--inset-deep);
    box-shadow: 0 0 0 40px var(--inset-deep);
    transform: translateY(1px);
  }
  .edge {
    background: var(--edge);
    clip-path: shape(evenodd from var(--R) 0, var(--shape), var(--inset));
    transition: background var(--dur-state) var(--ease-enter);
  }
  /* The keys, over the lip. */
  .scope {
    position: relative;
    z-index: 1;
    grid-area: 2 / 3 / 4 / 4;
  }
  /* The recent searches in the pocket, laid out exactly as they rest before
     the lip (the same mark and words on the same pixels), so they take over
     from the recess in place and stay put while the outline opens round them,
     as the words after the lip do (owner smoke, 2026-12-08). Then the
     clear-all, which fades in once the outline has opened. Scrolled sideways
     when they don't fit (the arrow keys bring theirs into view). */
  .pocket {
    position: relative;
    z-index: 1;
    grid-area: 2 / 1 / 4 / 3;
    display: flex;
    align-items: center;
    min-width: 0;
    padding: 0 6px 0 var(--recess-pad);
  }
  .pocket .forget {
    animation: pocket-in var(--dur-state) var(--ease-enter) calc(var(--dur-view) * 0.7) backwards;
  }
  @keyframes pocket-in {
    from {
      opacity: 0;
    }
  }
  /* Its end pads under the fade, so a row that fits shows whole. */
  .recents {
    display: flex;
    align-items: center;
    flex: 0 1 auto;
    min-width: 0;
    padding: 2px 12px 2px 0;
    overflow-x: auto;
    scrollbar-width: none;
    mask-image: linear-gradient(to right, #000 calc(100% - 12px), transparent);
  }
  .forget {
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    color: var(--text-muted);
  }
  .forget:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  /* A recess's words (owner pick "B, with icons"): the kind's mark, muted,
     under the field's own icon; then plain words with a faint underline, a
     dot between them. No shape, so they never read as one of the round scope
     keys; the one the pointer or the arrow keys are on takes a 16% `--tone`
     wash and an underline in `--tone`. */
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    margin-right: 5px;
    color: var(--text-muted);
  }
  .item {
    display: inline-flex;
    align-items: center;
    flex: none;
    min-width: 0;
    max-width: 170px;
  }
  .dot {
    padding-inline: 4px;
    color: color-mix(in srgb, var(--text-muted) 70%, transparent);
  }
  .link {
    min-width: 0;
    height: 24px;
    padding: 0 3px;
    border-radius: 4px;
    overflow: hidden;
    color: color-mix(in srgb, var(--text) 88%, transparent);
    font-size: 12.5px;
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, var(--text) 22%, transparent);
    text-overflow: ellipsis;
    text-underline-offset: 3px;
    white-space: nowrap;
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter),
      text-decoration-color var(--dur-state) var(--ease-enter);
  }
  .link:hover,
  .link:focus-visible,
  .link.active {
    background: color-mix(in srgb, var(--tone) 16%, transparent);
    color: var(--text);
    text-decoration-color: color-mix(in srgb, var(--tone) 70%, transparent);
  }
  /* The words before the lip hand over to the pocket's recent searches, which
     lie on the same pixels, at once both ways, so nothing blinks. With no
     recent search the pocket lists nothing and they stay. */
  .listing .side.start {
    visibility: hidden;
  }
  .scoped .row {
    margin-top: 6px;
  }
  /* The suggestions in the recesses beside the lip: the tray takes the slab's
     columns (a subgrid), so each side fills its wing's width and the lip stays
     centred (the wings' columns are `minmax(0, 1fr)`, so a long chip never
     widens one). Under the field's line and outside the outline, so they read
     as resting in the recess, not inside the field. */
  /* One row: chips that would wrap are clipped (CSS, not a measured count,
     so the queue glide sees the final layout). Centred under the field. */
  .row,
  .side,
  .tray {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
    /* 30px chips plus room for the focus ring; a wrapped row starts below. */
    height: 34px;
    padding: 2px;
    overflow: hidden;
  }
  .tray {
    grid-area: 2 / 1 / 4 / -1;
    display: grid;
    grid-template-columns: subgrid;
    align-items: center;
    height: auto;
    padding: 0;
    margin-top: 0;
    overflow: visible;
  }
  /* Level with the lip's keys, with room above and below in the recess. The
     words start under the field's icon (`--recess-pad`) and run inwards;
     after the lip they end as far from the field's other side. */
  .side {
    grid-row: 1;
    align-items: center;
    gap: 0;
    height: 30px;
  }
  .side.start {
    grid-column: 1;
    justify-content: flex-start;
    padding-left: var(--recess-pad);
  }
  .side.end {
    grid-column: 5;
    justify-content: flex-end;
    padding-right: var(--recess-pad);
  }
  /* A field too narrow for words beside the lip: one row under it again. */
  @container search (max-width: 560px) {
    .tray {
      grid-area: 4 / 1 / 5 / -1;
      display: flex;
      align-items: center;
      height: 34px;
      padding: 2px;
      margin-top: 16px;
      overflow: hidden;
    }
    .side,
    .listing .side.start {
      display: contents;
      visibility: visible;
    }
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 240px;
    height: 30px;
    padding: 0 12px 0 10px;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface-1);
    color: var(--text-muted);
    font-size: 13px;
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  /* An artist's chip has no mark, so the name sits centred. */
  .chip.plain {
    padding-inline: 12px;
  }
  .chip span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip:hover,
  .chip:focus-visible {
    background: var(--surface-3);
    color: var(--text);
  }
  .shelf {
    margin-bottom: 10px;
  }
  /* The body's reveal (see `ready`): chips, New to you, then TIDAL's rows. */
  .reveal,
  .chips {
    animation: explore-in var(--dur-view) var(--ease-enter) backwards;
  }
  .reveal.later {
    animation-delay: 60ms;
  }
  @keyframes explore-in {
    from {
      opacity: 0;
      transform: translateY(var(--rise));
    }
  }
  /* The results' type filter: the same chips, the chosen one filled with
     the accent. */
  .kinds .chip {
    padding: 0 14px;
  }
  /* A corrected search says what it searched for, under the chips. */
  .corrected {
    margin: 0;
    color: var(--text-muted);
    font-size: 13px;
    text-align: center;
  }
  .corrected strong {
    color: var(--text);
    font-weight: 600;
  }
  .kinds .chip[aria-pressed="true"] {
    border-color: transparent;
    background: var(--accent);
    color: var(--on-accent);
  }
</style>
