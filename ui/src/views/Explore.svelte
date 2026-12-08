<script lang="ts">
  import { untrack } from "svelte";
  import { api, type HistoryEntry, type PageItem, type PageSection, type SearchKind } from "../lib/api";
  import Carousel from "../lib/components/Carousel.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import SearchResultsView from "../lib/components/SearchResultsView.svelte";
  import SearchTopView from "../lib/components/SearchTopView.svelte";
  import SearchScopeSwitch from "../lib/components/SearchScopeSwitch.svelte";
  import SourceNotice from "../lib/components/SourceNotice.svelte";
  import SourcePanel from "../lib/components/SourcePanel.svelte";
  import { buildNewToYou, topArtistNames, type NewArtist } from "../lib/exploreSuggest";
  import { cardRowFromPageItem, type CardRow } from "../lib/cardRows";
  import { tidalDtoRef } from "../lib/refs";
  import { splitQuickLinks, withoutVideoLinks } from "../lib/pageLinks";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import PageSections from "../lib/components/PageSections.svelte";
  import { libraryErrorMessage, openLocalSetup } from "../lib/localLibrary";
  import { playLocalRows } from "../lib/localPlayback";
  import SearchField from "../lib/components/SearchField.svelte";
  import { createSearch } from "../lib/search.svelte";
  import { lastSearch } from "../lib/lastSearch";
  import { searchHistory } from "../lib/searchHistory.svelte";
  import { createSearchPages } from "../lib/searchPages.svelte";
  import { playSearchFrom } from "../lib/searchPlay";
  import { sourceBlock, sourceKinds, tidalBlock, type BlockKind } from "../lib/searchBlocks";
  import { kindsWithResults, searchCorrecting } from "../lib/searchResults";
  import { canAnswer, searchSources, sourceLabel, sourceNotice, type PanelData } from "../lib/searchTabs";
  import { ALL, inScope, resolveScope, scopeOptions, scopePlaceholder, searchScope, stepScope } from "../lib/searchScope.svelte";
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
  /// The light behind the field: one patch per source, spread across it on All,
  /// the picked one alone and centred otherwise.
  const lights = $derived(options.filter((option) => option.value !== ALL));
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
      data: entry.key === "tidal" ? tidalPanel : panelOf(entry),
    })),
  );

  /// The source scope on screen; null on All and on TIDAL's.
  const activeSource = $derived(
    activeTab === ALL || activeTab === "tidal" ? null : (tabSources.find((entry) => entry.key === activeTab) ?? null),
  );
  const activePanel = $derived(activeSource ? panelOf(activeSource) : null);
  const activeKinds = $derived<SearchKind[]>(
    activeSource ? sourceKinds(sourceSearch.answer(activeSource.key)?.hits ?? { tracks: [], albums: [], artists: [] }) : [],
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

<!-- Capped and centred, so a wide window doesn't pull the columns apart; the
     title, the browse rows and the results share the one edge. -->
<div class="explore">
<header class="page-head explore-head" class:searching>
<h2>{t("route.explore")}</h2>
<div class="search-block" class:scoped={options.length > 0}>
{#if lights.length > 0}
  <!-- The scope's light behind the field (AR-11): it moves only when the scope
       changes. -->
  <div class="scope-light" aria-hidden="true">
    {#each lights as light, i (light.value)}
      <i
        data-source-tone={light.tone}
        class:lit={light.value === activeScope}
        class:out={activeScope !== ALL && light.value !== activeScope}
        style:--x={`${((i + 0.5) / lights.length) * 100}%`}
      ></i>
    {/each}
  </div>
{/if}
<div class="field" data-source-tone={picked && picked.value !== ALL ? picked.tone : undefined}>
  <SearchField
    value={search.query}
    oninput={onSearchInput}
    onsearch={runSearch}
    busy={activeBusy && activeHasResults}
    icon={fieldIcon}
    {placeholder}
  />
</div>
{#if options.length > 0}
  <!-- Where the search looks (UP-D1): All, or one source, on a lip hanging from
       the field. Shown before anything is typed, so the first search already asks
       only what is picked. -->
  <div class="scope">
    <SearchScopeSwitch value={activeScope} {options} label={t("search.tabs")} onchange={pick} />
  </div>
{/if}
{#if ready && tidalBrowse && !searching && chips.length > 0}
  <div class="chips" role="group" aria-label={t("search.suggestions")}>
    {#each chips as chip (chip.value)}
      <button
        type="button"
        class="chip"
        onclick={() => {
          history.record(chip.value);
          runSearch(chip.value);
        }}
        title={chip.recent ? t("search.again", { query: chip.value }) : t("search.for", { query: chip.value })}
      >
        <Icon name={chip.recent ? "history" : "user"} size={13} />
        <span>{chip.value}</span>
      </button>
    {/each}
  </div>
{/if}
{#if searching && activeTab !== ALL && chipKinds.length > 1}
  <!-- The results' type filter, in the suggestion chips' place. -->
  <div class="chips kinds" role="group" aria-label={t("search.showResults")}>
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
    position: relative;
    isolation: isolate;
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: min(680px, 100%);
    margin-inline: auto;
  }
  /* Over the lip, so the recent-searches dropdown covers it. */
  .field {
    position: relative;
    z-index: 2;
  }
  .field[data-source-tone] {
    --search-icon-color: var(--tone);
  }
  /* The scope's lip hangs from the field's bottom edge, centred; the chips
     sit a step further down. */
  .scope {
    position: relative;
    z-index: 1;
    display: flex;
    justify-content: center;
  }
  .scoped .scope {
    margin-top: -10px;
  }
  .scoped .chips {
    margin-top: 6px;
  }
  /* The lip follows the field's hover and focus fills (app.css
     `.search-input`), so the two stay one object. */
  .search-block:has(:global(.search-bar-input:hover)) .scope {
    --lip-fill: var(--surface-3);
  }
  .search-block:has(:global(.search-bar-input:focus)) .scope {
    --lip-fill: color-mix(in srgb, var(--accent) 8%, var(--surface-2));
    --lip-line: color-mix(in srgb, var(--accent) 28%, var(--line));
  }
  /* The scope's light (AR-11): a soft patch per source behind the field,
     spread across it on All; a picked source's patch glides to the centre and
     widens while the others fade. It never moves on its own. */
  .scope-light {
    position: absolute;
    z-index: 0;
    top: -18px;
    left: -56px;
    right: -56px;
    height: 84px;
    pointer-events: none;
    filter: blur(30px);
  }
  .scope-light i {
    position: absolute;
    top: 22%;
    bottom: 22%;
    left: calc(var(--x) - 30%);
    width: 60%;
    border-radius: 50%;
    background: color-mix(in srgb, var(--tone) 34%, transparent);
    transition:
      left calc(var(--dur-view) * 3) var(--ease-enter),
      transform calc(var(--dur-view) * 3) var(--ease-enter),
      opacity calc(var(--dur-view) * 2) var(--ease-enter);
  }
  .scope-light i.lit {
    left: 20%;
    transform: scaleX(1.25);
  }
  .scope-light i.out {
    opacity: 0;
  }
  /* Reduced motion: the light changes by fading, never by gliding. */
  @media (prefers-reduced-motion: reduce) {
    .scope-light i {
      transition: opacity var(--dur-state) linear;
    }
  }
  /* One row: chips that would wrap are clipped (CSS, not a measured count,
     so the queue glide sees the final layout). Centred under the field. */
  .chips {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
    /* 30px chips plus room for the focus ring; a wrapped row starts below. */
    height: 34px;
    padding: 2px;
    overflow: hidden;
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
