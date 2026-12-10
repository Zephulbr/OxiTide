<script lang="ts">
  import { untrack } from "svelte";
  import { analysisStatus } from "../lib/analysisStatus.svelte";
  import {
    api,
    LOCAL_ANALYSIS_CHANGED_EVENT,
    LOCAL_MIXES_CHANGED_EVENT,
    type Artist,
    type FeedActivity,
    type HomeExtras,
    type LocalMixShelf as MixShelfDto,
    type LocalSoundMixes,
    type PageItem,
    type PageSection,
  } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import { editorialSections, feedAlbumItems, greeting, madeForYou, startPrompt, unseenCount } from "../lib/homeData";
  import { composeHome, localHome, splitHomeSections, tidalHome, type HomeBlock } from "../lib/homeCompose";
  import { buildSuggestions, type HomeSuggestions, type RadioSeed } from "../lib/homeSuggest";
  import { shortcutEntries, type ShortcutEntry } from "../lib/homeShortcuts";
  import { cardRowFromPageItem, type CardRow } from "../lib/cardRows";
  import { follow } from "../lib/follow";
  import { openAnalysisSetting, playMix } from "../lib/localMixes";
  import type { Nav } from "../lib/nav.svelte";
  import { playlistRecency } from "../lib/playlistRecency.svelte";
  import type { Player } from "../lib/player.svelte";
  import { playArtistRadio, playTrackRadio } from "../lib/radio";
  import { settingsJump, TIDAL_SIGN_IN_ROW } from "../lib/settingsJump.svelte";
  import { sources as sourceList } from "../lib/sources.svelte";
  import { ALL, resolveScope, scopeOptions, scopePlaceholder, searchScope, stepScope } from "../lib/searchScope.svelte";
  import ScopeLight from "../lib/components/ScopeLight.svelte";
  import SearchScopePills from "../lib/components/SearchScopePills.svelte";
  import { createThrottledRead } from "../lib/throttledRead";
  import type { Toasts } from "../lib/toasts.svelte";
  import { invalidate, load as loadCached, peek, type Source } from "../lib/viewCache";
  import {
    feedSource,
    forYouSource,
    LOCAL_MIXES_KEY,
    LOCAL_SOUND_MIXES_KEY,
    localMixesSource,
    localSoundMixesSource,
  } from "../lib/viewData";
  import Carousel from "../lib/components/Carousel.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import HomeHero from "../lib/components/HomeHero.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import LocalMixShelf from "../lib/components/LocalMixShelf.svelte";
  import MediaCard from "../lib/components/MediaCard.svelte";
  import PageSections from "../lib/components/PageSections.svelte";
  import RewindCard from "../lib/components/RewindCard.svelte";
  import SearchField from "../lib/components/SearchField.svelte";
  import { homeSearch } from "../lib/homeSearch.svelte";
  import { t } from "../lib/i18n.svelte";

  let {
    nav,
    player,
    toasts,
    tidalSignedIn = true,
  }: {
    nav: Nav;
    player: Player;
    toasts: Toasts;
    /// TIDAL holds a session (the window's gate). Home asks TIDAL for nothing without one.
    tidalSignedIn?: boolean;
  } = $props();

  /// Home is every source's (V2-D11): Local's shelves, TIDAL's personal rows, then TIDAL's
  /// editorial rows (`lib/homeCompose.ts` orders them). Each source's rows load only
  /// while that source can answer, so a Local-only Home never asks TIDAL anything and
  /// a TIDAL-only Home is today's.
  const local = $derived(localHome(sourceList.list));
  const tidal = $derived(tidalHome(sourceList.list, tidalSignedIn));

  const searchShown = homeSearch();
  let query = $state("");
  /// The launcher's scope switch (UP-D1): the same options and remembered scope
  /// as Explore's. The picked source lends the field its mark and colour.
  const scopes = $derived(scopeOptions(sourceList.list));
  const scopeShown = $derived(resolveScope(sourceList.list, searchScope.value));
  const scopePicked = $derived(scopes.find((option) => option.value === scopeShown && option.value !== ALL));

  // While the launcher shows, the scope keys (UP-D2) move the scope it searches;
  // its placeholder names the new one.
  $effect(() => {
    if (!searchShown.shown) return;
    return searchScope.attach((step) => {
      const list = sourceList.list;
      const next = stepScope(list, resolveScope(list, searchScope.value), step);
      if (next !== null) searchScope.pick(next);
    });
  });

  // Every source reads through the page cache (lib/viewCache.ts). The
  // personal ones change with each play, so they always revalidate in the
  // background (`freshMs: 0`); the cache only removes the wait.
  const sources = {
    editorial: { key: "home:editorial", fetch: () => api.getHome() },
    shortcuts: {
      key: "home:shortcuts",
      fetch: async () => {
        const [playlists, mixes] = await Promise.allSettled([api.getUserPlaylists(), api.getFavoriteMixes()]);
        return {
          playlists: playlists.status === "fulfilled" ? playlists.value : [],
          mixes: mixes.status === "fulfilled" ? mixes.value : [],
        };
      },
      freshMs: 0,
    },
    // Shared with the Mixes and Feed pages (lib/viewData.ts).
    forYou: forYouSource(),
    feed: feedSource(),
    suggestions: {
      key: "home:suggestions",
      fetch: async () => buildSuggestions((await api.getHistoryPage(0, 60)).items, api),
      freshMs: 0,
    },
    // TIDAL's Rewind link and listening-history mixes (its v2 home feed).
    // They change monthly at most, so the default freshness is plenty.
    extras: { key: "home:extras", fetch: () => api.getHomeExtras() },
  } satisfies Record<string, Source<unknown>>;

  const cachedEditorial = peek(sources.editorial);
  let editorial = $state<PageSection[]>(cachedEditorial ?? []);
  let loading = $state(cachedEditorial === undefined);
  let error = $state("");

  let shortcuts = $state<ShortcutEntry[]>([]);
  let suggestions = $state<HomeSuggestions | null>(null);
  let mixes = $state<PageItem[]>([]);
  let releases = $state<FeedActivity[]>([]);
  let extras = $state<HomeExtras | null>(null);

  const rewind = $derived(extras?.rewind ?? null);
  const history = $derived(extras?.history ?? []);
  /// The For You feed can carry the history mixes too; they show in their own row.
  const madeMixes = $derived.by(() => {
    const ids = new Set(history.map((item) => item.id));
    return mixes.filter((item) => !ids.has(item.id));
  });

  const hour = new Date().getHours();
  const hello = greeting(hour);
  const prompt = startPrompt(hour);
  /// The continue-listening item (HomeHero, two slots) leads the Jump back in
  /// grid when there is a track; the grid's one-row rules shift for it.
  const current = $derived(player.state.current);

  const releaseItems = $derived(feedAlbumItems(releases));
  // Cards convert once, when their items change; the template reads them by index.
  const shortcutCards = $derived(shortcuts.map((entry) => cardRowFromPageItem(entry.item)));
  const mixCards = $derived(madeMixes.map(cardRowFromPageItem));
  const historyCards = $derived(history.map(cardRowFromPageItem));
  const releaseCards = $derived(releaseItems.map(cardRowFromPageItem));
  const unseen = $derived(unseenCount(releases));
  /// TIDAL's own home rows split into the personal ones (its mixes: the signal is in
  /// `isPersonalSection`) and the editorial rest. An item the Made-for-you or listening
  /// history row already shows is not shown twice.
  const homeSplit = $derived(
    splitHomeSections(editorial, new Set([...mixes, ...history].map((item) => item.id))),
  );
  const personalHome = $derived(homeSplit.personal.slice(0, 2));
  const trimmed = $derived(editorialSections(homeSplit.editorial));

  const mixesSource = localMixesSource();
  const soundSource = localSoundMixesSource();
  let shelves = $state<MixShelfDto[]>([]);
  /// Local's shelves have been read once, so "no shelves yet" is true and not early.
  let shelvesLoaded = $state(false);
  let sound = $state<LocalSoundMixes | null>(null);
  /// *Analyse library*, read when Home asks Local: it is changed on the Settings page only,
  /// and Home is mounted again on the way back.
  let analysisOn = $state<boolean | null>(null);
  const blocks = $derived(
    composeHome({ local, tidal, shelves, shelvesLoaded, sound, analysisOn, analysis: analysisStatus.status }),
  );
  /// The invitation is all Home has (TIDAL is the only source and signed out): it becomes a
  /// centred panel, so the page does not read as one that failed to load (T45 1).
  const inviteOnly = $derived(blocks.length === 1 && blocks[0].kind === "tidal-invite");

  /// Recently played albums, as album cards.
  const albumItems = $derived<PageItem[]>(
    (suggestions?.albums ?? []).slice(0, 12).map((group) => ({
      id: String(group.albumId),
      title: group.album,
      subtitle: group.artistName,
      item_type: "ALBUM",
      artwork: group.cover,
      artist_refs: [{ id: group.artistId, name: group.artistName }],
    })),
  );
  const albumCards = $derived(albumItems.map(cardRowFromPageItem));
  const radios = $derived(suggestions?.radios ?? []);
  const similar = $derived<PageItem[]>(
    (suggestions?.similar ?? []).slice(0, 12).map((artist: Artist) => ({
      id: String(artist.id),
      title: artist.name,
      subtitle: t("card.artist"),
      item_type: "ARTIST",
      artwork: artist.picture ?? artist.cover_fallback ?? null,
    })),
  );
  const similarCards = $derived(similar.map(cardRowFromPageItem));
  const radioCards = $derived(radios.map((seed) => cardRowFromPageItem(radioCard(seed))));

  async function load() {
    if (peek(sources.editorial) === undefined) loading = true;
    error = "";
    try {
      await loadCached(sources.editorial, (sections) => (editorial = sections));
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  /// Shelves reveal together once the personal sources have settled (or after
  /// REVEAL_CAP_MS, whatever has arrived by then). Shown on arrival, a late
  /// shelf (suggestions resolve in a second round) inserted itself above ones
  /// already on screen and shoved the rest of Home down. TIDAL's editorial
  /// rows sit below them all, so they wait too. A revisit with every personal
  /// source cached reveals at once.
  const REVEAL_CAP_MS = 2500;
  /// What each source's reveal waits on. TIDAL's own home rows are part of it now:
  /// the personal ones among them join the personal block, so a late arrival
  /// would insert itself above rows already on screen.
  const tidalSources = [
    sources.editorial,
    sources.shortcuts,
    sources.forYou,
    sources.feed,
    sources.suggestions,
    sources.extras,
  ];
  let tidalSettled = $state(false);
  let localSettled = $state(false);
  let soundSettled = $state(false);
  // svelte-ignore state_referenced_locally
  let capped = $state(
    sourceList.list.length > 0 &&
      [...(tidal === "live" ? tidalSources : []), ...(local === "on" ? [mixesSource, soundSource] : [])].every(
        (source) => peek(source as Source<unknown>) !== undefined,
      ),
  );
  /// Which sources can answer is known: the source list has answered (an IPC round trip
  /// after the window opens, so a first Home can mount before it), or the cap passed
  /// without it (the read failed; an empty list is TIDAL's, as before sources existed).
  /// Until then Home asks no source and shows its spinner, so a source switched off is
  /// never asked and no block shows only to give way to the spinner again.
  const answered = $derived(sourceList.list.length > 0 || capped);
  const ready = $derived(
    answered &&
      (((tidal !== "live" || tidalSettled) && (local !== "on" || (localSettled && soundSettled))) || capped),
  );

  /// One personal source: settles on its first value (cached or fetched) or
  /// on failure; a failed source leaves its shelf hidden.
  function part<T>(source: Source<T>, apply: (value: T) => void): Promise<void> {
    return new Promise((resolve) => {
      loadCached(source, (value) => {
        apply(value);
        resolve();
      })
        .catch(() => {})
        .finally(resolve);
    });
  }

  /// Every personal shelf loads on its own and stays hidden when its source
  /// fails or is empty, so a new account or a flaky endpoint never blanks Home.
  async function loadPersonal() {
    const recency = playlistRecency();
    await Promise.all([
      load(),
      part(sources.shortcuts, ({ playlists, mixes: favMixes }) => {
        const owned = [...playlists].sort((a, b) => recency.rank(b.uuid) - recency.rank(a.uuid));
        shortcuts = shortcutEntries(owned, favMixes, 8);
      }),
      part(sources.forYou, (sections) => (mixes = madeForYou(sections))),
      part(sources.feed, (feed) => (releases = feed)),
      part(sources.suggestions, (built) => (suggestions = built)),
      part(sources.extras, (value) => (extras = value)),
    ]);
    tidalSettled = true;
  }

  /// Local's shelves. A failed read leaves them hidden (and "none yet" unsaid).
  async function loadLocal() {
    try {
      await loadCached(mixesSource, (value) => {
        shelves = value;
        shelvesLoaded = true;
      });
    } catch {
      // Hidden, like a TIDAL shelf whose source failed.
    } finally {
      localSettled = true;
    }
  }

  /// An event said the cached sound mixes are out of date; the next read drops them.
  let soundStale = false;

  /// Local's sound mixes and the analysed count. A failed read leaves what is shown. The
  /// answer can take a while (the PC re-reads the analyses when their count has moved), so the
  /// reveal takes the first value it gets, cached or fetched.
  async function loadSound() {
    if (soundStale) {
      soundStale = false;
      invalidate(LOCAL_SOUND_MIXES_KEY);
    }
    try {
      await loadCached(soundSource, (value) => {
        sound = value;
        soundSettled = true;
      });
    } catch {
      // Hidden, as the other shelves.
    } finally {
      soundSettled = true;
    }
  }

  async function loadAnalysisSetting() {
    try {
      analysisOn = (await api.getConfig()).local.analysis;
    } catch {
      // Unknown: no row that would depend on it.
    }
  }

  /// While the library is analysed the backend reports about once a second; one read every
  /// five is enough for the "N of M" row and for shelves to appear.
  const SOUND_REREAD_MS = 5000;
  const soundReads = createThrottledRead(loadSound, SOUND_REREAD_MS);
  function rereadSound(now: boolean) {
    soundStale = true;
    soundReads.request({ now });
  }
  $effect(() => () => soundReads.dispose());

  // The reveal cap runs once, from mount; a source changing state does not restart it.
  $effect(() => {
    const timer = setTimeout(() => (capped = true), REVEAL_CAP_MS);
    return () => clearTimeout(timer);
  });

  // Each source is asked once it can answer, and again only when its own state changes
  // (TIDAL signing in, Local switched on), so one source's change never re-asks the
  // other. Untracked: cached sources apply synchronously; their reads must not make
  // these effects re-run on their own writes.
  $effect(() => {
    if (!answered || tidal !== "live") return;
    untrack(() => void loadPersonal());
  });
  $effect(() => {
    if (!answered || local !== "on") return;
    untrack(() => {
      void loadLocal();
      void loadAnalysisSetting();
      // Read once, then kept by the backend's events: it says when the count can no
      // longer move.
      analysisStatus.start();
      soundReads.request({ now: true });
    });
  });

  // The shelves changed (a scan, a finished local play, a new day): ask again. The sources
  // are `freshMs: 0`, so a Home opened after an event it missed asks again on its own. The
  // sound mixes also appear as the library is analysed, which the backend does not announce
  // as a change of the shelves.
  $effect(() => {
    if (local !== "on") return;
    const follows = [
      follow(LOCAL_MIXES_CHANGED_EVENT, () => {
        invalidate(LOCAL_MIXES_KEY);
        void loadLocal();
        rereadSound(true);
      }),
      follow(LOCAL_ANALYSIS_CHANGED_EVENT, () => rereadSound(false)),
    ];
    return () => follows.forEach(({ stop }) => stop());
  });

  /// The invitation's Sign in: Settings, scrolled to TIDAL's sign-in form with focus on it
  /// (Settings opens on Sources, but TIDAL's card can sit below Local's).
  function openTidalSignIn() {
    settingsJump.request(TIDAL_SIGN_IN_ROW);
    nav.goto({ name: "settings" });
  }

  function openMix(shelf: MixShelfDto) {
    nav.goto({ name: "local-mix", id: shelf.id });
  }

  function blockKey(block: HomeBlock): string {
    return block.kind === "local-shelves" ? `local-shelves:${block.part}` : block.kind;
  }
  /// A shelf that throws while rendering drops out like one whose source
  /// failed. The shelves reveal in one update, so without a boundary each,
  /// one bad shelf would abort the reveal and leave Home on its spinner.
  function shelfFailed(error: unknown) {
    console.error("Home shelf failed to render", error);
  }

  function open(card: CardRow): (() => void) | undefined {
    const route = card.route;
    return route ? () => nav.goto(route) : undefined;
  }

  function radioCard(seed: RadioSeed): PageItem {
    // `MIX_LIST` gives the card the radio badge; the click starts the radio
    // instead of routing to a mix page.
    return {
      id: seed.key,
      title: seed.title,
      subtitle: seed.subtitle,
      item_type: "MIX_LIST",
      artwork: seed.cover,
    };
  }

  function startRadio(seed: RadioSeed) {
    void (seed.kind === "artist"
      ? playArtistRadio(seed.id, toasts, seed.title)
      : playTrackRadio(seed.id, toasts, seed.title));
  }
</script>

<div class="home">
  <header class="masthead" class:with-search={searchShown.shown}>
    <h2>{hello}</h2>
    {#if !current}<p class="muted">{prompt}</p>{/if}
    {#if searchShown.shown}
      <!-- A launcher: a submitted search opens Explore with the results
           (spec 2026-11-17 SD-D2); Home never shows results itself. It searches
           the scope picked last (UP-D1), which its placeholder names. -->
      <div class="home-search">
        <ScopeLight options={scopes} value={scopeShown} />
        <SearchField
          compact
          value={query}
          placeholder={scopePlaceholder(sourceList.list, searchScope.value)}
          icon={scopePicked?.icon ?? "search"}
          tone={scopePicked?.tone}
          oninput={(value) => (query = value)}
          onsearch={(value) => {
            const q = value.trim();
            if (q) nav.goto({ name: "explore", q, scope: searchScope.value });
          }}
          end={scopes.length > 0 ? scopeSwitch : undefined}
        />
        {#snippet scopeSwitch()}
          <!-- The scope (UP-D1) inside the field's end, icons that open their
               name (the owner's pick "B2"); Explore's is the lip. -->
          <SearchScopePills
            value={scopeShown}
            options={scopes}
            label={t("search.tabs")}
            onchange={(key) => searchScope.pick(key)}
          />
        {/snippet}
      </div>
    {/if}
  </header>

  <!-- Jump back in shows at once when there is a track to resume (its tiles
       lead the row); the shortcuts fill the rest of that one row at the
       reveal, so nothing below moves. -->
  <svelte:boundary onerror={shelfFailed}>
  {#if current || (ready && shortcuts.length > 0)}
    <section class="block" aria-labelledby="home-jump">
      <h3 id="home-jump">{t("home.jumpBackIn")}</h3>
      <!-- The frame is the size container, so the queries below can also
           restyle the grid itself (an element cannot query its own size). -->
      <div class="jump pane">
      <div class="shortcuts" class:continuing={current}>
        <HomeHero {player} go={(route) => nav.goto(route)} onerror={(e) => toasts.show(errorMessage(e), { severity: "error" })} />
        {#if ready}
          {#each shortcuts as entry, i (entry.key)}
            <div class="shortcut">
              <MediaCard
                card={shortcutCards[i]}
                variant="row"
                thumb={88}
                gapless
                collage={entry.playlist}
                onclick={() => nav.goto(entry.route)}
              />
            </div>
          {/each}
        {/if}
      </div>
      </div>
    </section>
  {/if}
  </svelte:boundary>

  <!-- TIDAL's personal rows: its own history-driven shelves, then the personal rows
       of TIDAL's home. They show only while TIDAL is live (`composeHome`). -->
  {#snippet tidalPersonal()}
  <!-- TIDAL Rewind, while TIDAL's feed carries it: a link out to the
       year-in-review site. -->
  <svelte:boundary onerror={shelfFailed}>
  {#if rewind}
    <section class="block rewind-block" aria-label={t("home.rewindEyebrow")}>
      <RewindCard link={rewind} onerror={(e) => toasts.show(errorMessage(e), { severity: "error" })} />
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if albumItems.length > 0}
    <section class="block">
      <Carousel title={t("home.recentlyPlayed")}>
        {#snippet controls()}
          <button type="button" class="view-all" onclick={() => nav.goto({ name: "history", tab: "recent" })}>
            {t("route.history")}
          </button>
        {/snippet}
        {#each albumCards as card (card.id)}
          <MediaCard {card} variant="mini" onclick={open(card)} />
        {/each}
      </Carousel>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if history.length > 0}
    <section class="block">
      <Carousel title={t("home.listeningHistory")}>
        {#snippet controls()}
          <button
            type="button"
            class="view-all"
            onclick={() => nav.goto({ name: "section", source: "listeningHistory", title: t("home.listeningHistory") })}
          >
            {t("search.seeAll")}
          </button>
        {/snippet}
        {#each historyCards as card (card.id)}
          <MediaCard {card} variant="carousel" onclick={open(card)} />
        {/each}
      </Carousel>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if madeMixes.length > 0}
    <section class="block">
      <Carousel title={t("home.madeForYou")}>
        {#snippet controls()}
          <button type="button" class="view-all" onclick={() => nav.goto({ name: "mixes" })}>{t("search.seeAll")}</button>
        {/snippet}
        {#each mixCards as card (card.id)}
          <MediaCard {card} variant="carousel" onclick={open(card)} />

        {/each}
      </Carousel>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if releaseItems.length > 0}
    <section class="block">
      <Carousel title={unseen > 0 ? t("home.newFromFollowedCount", { count: unseen }) : t("home.newFromFollowed")}>
        {#snippet controls()}
          <button type="button" class="view-all" onclick={() => nav.goto({ name: "feed" })}>{t("home.openFeed")}</button>
        {/snippet}
        {#each releaseCards as card (card.id)}
          <MediaCard {card} variant="carousel" onclick={open(card)} />
        {/each}
      </Carousel>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if radios.length > 0}
    <section class="block" aria-labelledby="home-explore">
      <h3 id="home-explore">{t("home.keepExploring")}</h3>
      <p class="hint muted">{t("home.keepExploringHint")}</p>
      <div class="radios pane">
        {#each radios as seed, i (seed.key)}
          <div class="radio">
            <MediaCard
              card={radioCards[i]}
              variant="row"
              thumb={108}
              gapless
              playButton
              onclick={() => startRadio(seed)}
            />
          </div>
        {/each}
      </div>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if suggestions?.similarTo && similar.length > 0}
    <section class="block">
      <Carousel title={t("home.becauseYouListen", { name: suggestions.similarTo.name })}>
        {#each similarCards as card (card.id)}
          <MediaCard {card} variant="carousel" onclick={open(card)} />
        {/each}
      </Carousel>
    </section>
  {/if}
  </svelte:boundary>

  <svelte:boundary onerror={shelfFailed}>
  {#if personalHome.length > 0}
    <section class="block">
      <PageSections sections={personalHome} {nav} {player} {toasts} source="home" />
    </section>
  {/if}
  </svelte:boundary>
  {/snippet}

  {#snippet mixShelf(title: string, mixShelves: MixShelfDto[])}
    <svelte:boundary onerror={shelfFailed}>
      <section class="block">
        <Carousel {title}>
          {#each mixShelves as shelf (shelf.id)}
            <LocalMixShelf {shelf} onopen={() => openMix(shelf)} onplay={() => void playMix(shelf, toasts)} />
          {/each}
        </Carousel>
      </section>
    </svelte:boundary>
  {/snippet}

  {#if !ready}
    <div class="pending"><Loading /></div>
  {:else}
    {#each blocks as block (blockKey(block))}
      {#if block.kind === "local-empty"}
        <section class="block local-empty">
          <p class="muted">{t("home.localEmpty")}</p>
          <button type="button" class="view-all" onclick={() => nav.goto({ name: "local-albums" })}>
            {t("home.localEmptyLink")}
          </button>
        </section>
      {:else if block.kind === "local-shelves"}
        {@render mixShelf(block.part === "fresh" ? t("home.localFresh") : t("home.localMore"), block.shelves)}
      {:else if block.kind === "local-sound"}
        {@render mixShelf(t("home.soundMixes"), block.shelves)}
      {:else if block.kind === "local-analysing"}
        <section class="block note">
          <p class="muted">{t("home.soundAnalysing", { analysed: block.analysed, needed: block.needed })}</p>
        </section>
      {:else if block.kind === "local-sound-unreachable"}
        <section class="block note">
          <p class="muted">{t("home.soundUnreachable", { analysed: block.analysed, needed: block.needed })}</p>
        </section>
      {:else if block.kind === "local-analysis-off"}
        <section class="block note">
          <p class="muted">{t("home.soundAnalysisOff")}</p>
          <button type="button" class="note-action" onclick={() => openAnalysisSetting(nav)}>
            {t("local.mix.openAnalysis")}
          </button>
        </section>
      {:else if block.kind === "tidal-personal"}
        {@render tidalPersonal()}
      {:else if block.kind === "tidal-invite" && inviteOnly}
        <section class="block invite-panel" aria-labelledby="home-sign-in-title">
          <span class="invite-icon"><Icon name="log-in" size={26} /></span>
          <h2 id="home-sign-in-title">{t("login.title")}</h2>
          <p class="muted">{t("home.tidalInvite")}</p>
          <Button variant="primary" icon="log-in" compact={false} onclick={openTidalSignIn}>
            {t("sources.tidal.signIn")}
          </Button>
        </section>
      {:else if block.kind === "tidal-invite"}
        <section class="block note invite">
          <p class="muted">{t("home.tidalInvite")}</p>
          <button type="button" class="note-action" onclick={openTidalSignIn}>
            {t("sources.tidal.signIn")}
          </button>
        </section>
      {:else}
        <section class="block editorial">
          {#if loading}
            <Loading />
          {:else if error}
            <ErrorState message={error} onRetry={load} />
          {:else if trimmed.length > 0}
            <div class="editorial-body">
              <p class="eyebrow">{t("home.fromTidal")}</p>
              <PageSections sections={trimmed} {nav} {player} {toasts} source="home" />
            </div>
          {/if}
        </section>
      {/if}
    {/each}
  {/if}
</div>

<style>
  .home {
    display: flex;
    flex-direction: column;
    padding-bottom: 16px;
  }
  .masthead {
    margin: 0 0 20px;
  }
  .masthead h2 {
    margin: 0;
    font-size: var(--page-title-size, 40px);
    line-height: 1.1;
  }
  .masthead p {
    margin: 4px 0 0;
  }
  /* The search field mirrors the greeting: the greeting on the content's
     left edge, the field on its right edge, both centred on the title's
     line (the prompt stays under the title). The page is the size
     container, so a narrow page stacks the field under the greeting in the
     same layout pass (CSS, not a measured width: the queue glide). */
  .home {
    container: home / inline-size;
  }
  .masthead.with-search {
    display: grid;
    grid-template-columns: auto minmax(0, 560px);
    justify-content: space-between;
    align-items: center;
    column-gap: 32px;
  }
  .with-search h2 {
    grid-area: 1 / 1;
  }
  .with-search p {
    grid-area: 2 / 1;
  }
  /* Positioned and isolated: the scope's light (ScopeLight) sits under the
     field inside it, never under the page. */
  .home-search {
    position: relative;
    isolation: isolate;
    grid-area: 1 / 2;
    min-width: 0;
  }
  @container home (width < 760px) {
    .masthead.with-search {
      grid-template-columns: minmax(0, 1fr);
    }
    .home-search {
      grid-area: auto;
      width: min(560px, 100%);
      margin-top: 14px;
    }
  }
  .block {
    margin-bottom: 18px;
    /* Shelves rise in as one sequence when Home reveals them (`ready`). */
    animation: shelf-in var(--dur-view) var(--ease-enter) backwards;
  }
  .block:nth-child(3) { animation-delay: 40ms; }
  .block:nth-child(4) { animation-delay: 80ms; }
  .block:nth-child(5) { animation-delay: 120ms; }
  .block:nth-child(n + 6) { animation-delay: 160ms; }
  /* The editorial rows rise on their own body instead, whether they are
     ready at the reveal or finish loading after it. */
  .block.editorial {
    animation: none;
  }
  .editorial-body {
    animation: shelf-in var(--dur-view) var(--ease-enter) 160ms backwards;
  }
  @keyframes shelf-in {
    from {
      opacity: 0;
      transform: translateY(var(--rise));
    }
  }
  .pending {
    margin-bottom: 18px;
  }
  .block > h3 {
    margin: 0 0 10px;
  }
  .jump {
    container: shortcuts / inline-size;
  }
  .shortcuts {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 10px 16px;
  }
  /* One row only: hide the cards that would wrap. n cards (240px min, 16px
     gaps) need 256n - 16 px. This is CSS, not a measured count, so it resolves
     in the same layout pass as any width change — the queue glide measures
     the final layout without a late reflow (a JS ResizeObserver count landed a
     frame later and made the page below jump). Up to 8 cards (Home caps it). */
  @container shortcuts (width < 2032px) {
    .shortcut:nth-child(n + 8) {
      display: none;
    }
  }
  @container shortcuts (width < 1776px) {
    .shortcut:nth-child(n + 7) {
      display: none;
    }
  }
  @container shortcuts (width < 1520px) {
    .shortcut:nth-child(n + 6) {
      display: none;
    }
  }
  @container shortcuts (width < 1264px) {
    .shortcut:nth-child(n + 5) {
      display: none;
    }
  }
  @container shortcuts (width < 1008px) {
    .shortcut:nth-child(n + 4) {
      display: none;
    }
  }
  @container shortcuts (width < 752px) {
    .shortcut:nth-child(n + 3) {
      display: none;
    }
  }
  @container shortcuts (width < 496px) {
    .shortcut:nth-child(n + 2) {
      display: none;
    }
  }
  /* With a track to resume, the continue-listening item (child 1) gets its
     own column at its content width (HomeHero sizes it to fit) and the
     shortcuts take the rest: k cards fit from 640 + 256k px. Below one card
     it is the whole row. */
  .shortcuts.continuing {
    grid-template-columns: minmax(0, 640px) repeat(auto-fill, minmax(240px, 1fr));
  }
  .continuing .shortcut:nth-child(n + 9) {
    display: none;
  }
  @container shortcuts (width < 2432px) {
    .continuing .shortcut:nth-child(n + 8) { display: none; }
  }
  @container shortcuts (width < 2176px) {
    .continuing .shortcut:nth-child(n + 7) { display: none; }
  }
  @container shortcuts (width < 1920px) {
    .continuing .shortcut:nth-child(n + 6) { display: none; }
  }
  @container shortcuts (width < 1664px) {
    .continuing .shortcut:nth-child(n + 5) { display: none; }
  }
  @container shortcuts (width < 1408px) {
    .continuing .shortcut:nth-child(n + 4) { display: none; }
  }
  @container shortcuts (width < 1152px) {
    .continuing .shortcut:nth-child(n + 3) { display: none; }
  }
  @container shortcuts (width < 896px) {
    .shortcuts.continuing { grid-template-columns: minmax(0, 1fr); }
    .continuing .shortcut { display: none; }
  }
  /* One card, about two shortcut columns wide; full width when narrower. */
  .rewind-block {
    max-width: min(560px, 100%);
  }
  .hint {
    margin: -6px 0 12px;
    font-size: 13px;
  }
  /* Keep exploring: wide radio rows with big art, open on the page. */
  .radios {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
    gap: 14px;
  }
  .view-all {
    color: var(--text-muted);
    font-size: 12.5px;
    margin-left: 6px;
  }
  .view-all:hover {
    color: var(--text);
  }
  .editorial {
    margin-top: 10px;
  }
  /* Local on, no shelf yet: a short line and a link; the sound mixes waiting for the
     analysis, or TIDAL signed out: one compact row. None is a card, so none takes a
     shelf's height. */
  .local-empty,
  .note {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 14px;
    padding: 12px 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
  }
  .local-empty p,
  .note p {
    margin: 0;
    flex: 1 1 280px;
  }
  .local-empty .view-all {
    margin-left: 0;
  }
  .note-action {
    height: 34px;
    padding: 0 16px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    border: 1px solid var(--line);
    font-weight: 600;
  }
  .note-action:hover {
    background: var(--surface-3);
  }
  /* TIDAL is the only source and signed out: the invitation is the page's one block, so it
     stands as a centred panel with the primary button rather than a lone compact row. */
  .invite-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    max-width: 30rem;
    margin: 32px auto 0;
    padding: 32px 24px;
    text-align: center;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
  }
  .invite-icon {
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  .invite-panel h2 {
    margin: 4px 0 0;
    font-size: 20px;
  }
  .invite-panel p {
    margin: 0 0 6px;
  }
  .eyebrow {
    margin: 0 0 4px;
    font-size: 11.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
</style>
