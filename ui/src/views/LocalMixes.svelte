<script lang="ts">
  import { untrack } from "svelte";
  import { analysisStatus } from "../lib/analysisStatus.svelte";
  import { api, type LocalMixKind, type LocalMixShelf as MixDto } from "../lib/api";
  import { clockOptions, TIME_OF_DAY } from "../lib/clock.svelte";
  import ArtistPortrait from "../lib/components/ArtistPortrait.svelte";
  import EmptyState from "../lib/components/EmptyState.svelte";
  import ErrorState from "../lib/components/ErrorState.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Loading from "../lib/components/Loading.svelte";
  import LocalMixShelf from "../lib/components/LocalMixShelf.svelte";
  import PageLinkGrid from "../lib/components/PageLinkGrid.svelte";
  import { localHome } from "../lib/homeCompose";
  import { i18n, t } from "../lib/i18n.svelte";
  import { createLocalMixFeed } from "../lib/localMixFeed.svelte";
  import { openLocalSetup } from "../lib/localLibrary";
  import { openAnalysisSetting, playMix } from "../lib/localMixes";
  import { mixTitle } from "../lib/mixTitle";
  import type { Nav } from "../lib/nav.svelte";
  import { soundMixState } from "../lib/soundMixes";
  import { tidalEnabled } from "../lib/sourceGate";
  import { sources } from "../lib/sources.svelte";
  import type { Toasts } from "../lib/toasts.svelte";

  /// Every one of Local's mixes on one page (V2-D15), in families that each look like what
  /// they are: what the listener plays, by sound, artists, decades, genres. A mix the plays
  /// do not make yet keeps its place in *For you* and says what it waits for. Home has a few
  /// of them in one row.
  let { nav, toasts }: { nav: Nav; toasts: Toasts } = $props();

  const feed = createLocalMixFeed();
  const on = $derived(localHome(sources.list) === "on");
  const local = $derived(sources.get("local"));
  const withTidal = $derived(tidalEnabled(sources.list));

  /// *Analyse library* and the hour the mixes change at: Settings changes them, and this page
  /// is mounted again on the way back.
  let analysisOn = $state<boolean | null>(null);
  let dayStart = $state<number | null>(null);

  $effect(() => {
    if (!on) return;
    return untrack(() => {
      analysisStatus.start();
      api
        .getConfig()
        .then((config) => {
          analysisOn = config.local.analysis;
          dayStart = config.local.mixes_day_start_hour;
        })
        .catch(() => {
          // Unknown: no line that would depend on either.
        });
      return feed.start();
    });
  });

  const of = (kind: LocalMixKind) => feed.shelves.filter((shelf) => shelf.kind === kind);

  /// *For you*: four places, the mixes that are there first. *Never played* has nothing to
  /// wait for (all of it was played), so it goes when it is not there.
  const forYou = $derived.by(() => {
    const place = (kind: LocalMixKind, waiting: string | null) => ({ kind, mix: of(kind)[0] ?? null, waiting });
    return [
      place("on_repeat", t("localMixes.waiting.onRepeat")),
      place("recent", t("localMixes.waiting.recent")),
      place("rediscover", t("localMixes.waiting.rediscover")),
      place("never_played", null),
    ]
      .filter((entry) => entry.mix !== null || entry.waiting !== null)
      .sort((a, b) => Number(a.mix === null) - Number(b.mix === null));
  });

  const bySound = $derived(soundMixState(feed.sound, analysisOn, analysisStatus.status));
  const artists = $derived(of("artist"));
  /// Oldest first: a time line. (The backend lists the newest first.)
  const decades = $derived([...of("decade")].sort((a, b) => (a.parts.decade ?? 0) - (b.parts.decade ?? 0)).map(tile));
  const genres = $derived(of("genre").map(tile));

  /// A mix as a tile: its short name, with the artists most of it is by under it.
  function tile(mix: MixDto) {
    const title =
      mix.kind === "decade"
        ? t("localMixes.decade", { decade: String(mix.parts.decade ?? "") })
        : (mix.parts.genre ?? mixTitle(mix));
    return { title, api_path: mix.id, sub: mix.artists.join(", ") };
  }

  /// The hour as a clock says it, on the PC's clock.
  const reshuffle = $derived.by(() => {
    if (dayStart === null) return null;
    const at = new Date(2026, 0, 5, dayStart);
    return new Intl.DateTimeFormat(i18n.locale, clockOptions(TIME_OF_DAY)).format(at);
  });

  const open = (id: string) => nav.goto({ name: "local-mix", id });
</script>

{#snippet head(title: string, note: string)}
  <div class="head">
    <h3>{title}</h3>
    <p>{note}</p>
  </div>
{/snippet}

{#snippet card(mix: MixDto)}
  <LocalMixShelf shelf={mix} grid onopen={() => open(mix.id)} onplay={() => void playMix(mix, toasts)} />
{/snippet}

<div class="mixes">
  <header class="page-head">
    <div class="title-block">
      <h2>{t("route.mixes")}</h2>
      {#if on && feed.loaded}
        <span class="summary">
          <span>{t("localMixes.intro")}</span>
          {#if reshuffle !== null}<span>{t("localMixes.reshuffle", { time: reshuffle })}</span>{/if}
        </span>
      {/if}
    </div>
  </header>

  {#if !on}
    <EmptyState
      message={t("localMixes.off")}
      action={local?.state === "needs_setup" ? { label: t("nav.local.setUp"), run: () => openLocalSetup(nav) } : undefined}
    />
  {:else if !feed.loaded && feed.error === ""}
    <Loading />
  {:else if !feed.loaded}
    <ErrorState message={feed.error} onRetry={() => void feed.refresh()} />
  {:else if feed.shelves.length === 0 && bySound?.kind !== "mixes"}
    <EmptyState message={t("home.localEmpty")} />
  {:else}
    <section>
      {@render head(t("localMixes.forYou"), withTidal ? t("localMixes.forYouTidal") : t("localMixes.forYouLocal"))}
      <div class="cards">
        {#each forYou as entry (entry.kind)}
          {#if entry.mix}
            {@render card(entry.mix)}
          {:else}
            <div class="waiting">
              <span class="place"><Icon name="clock" size={18} /><span>{entry.waiting}</span></span>
              <span class="name">{mixTitle({ kind: entry.kind, parts: {} })}</span>
              <span class="muted">{t("localMixes.notYet")}</span>
            </div>
          {/if}
        {/each}
      </div>
    </section>

    {#if bySound}
      <section>
        {@render head(t("localMixes.bySound"), t("localMixes.bySoundNote"))}
        {#if bySound.kind === "mixes"}
          <div class="cards">
            {#each bySound.shelves as mix (mix.id)}{@render card(mix)}{/each}
          </div>
        {:else if bySound.kind === "analysing"}
          <p class="line">{t("home.soundAnalysing", { analysed: bySound.analysed, needed: bySound.needed })}</p>
        {:else if bySound.kind === "unreachable"}
          <p class="line">{t("home.soundUnreachable", { analysed: bySound.analysed, needed: bySound.needed })}</p>
        {:else}
          <p class="line">
            {t("home.soundAnalysisOff")}
            <button type="button" class="link" onclick={() => openAnalysisSetting(nav)}>{t("local.mix.openAnalysis")}</button>
          </p>
        {/if}
      </section>
    {/if}

    {#if artists.length > 0}
      <section>
        {@render head(t("route.artists"), t("localMixes.artistsNote"))}
        <ul class="artists">
          {#each artists as mix (mix.id)}
            {@const name = mix.parts.artist?.name ?? ""}
            <li>
              <button type="button" class="artist" aria-label={t("card.open", { title: mixTitle(mix) })} onclick={() => open(mix.id)}>
                <span class="disc"><ArtistPortrait picture={mix.picture ?? mix.covers[0] ?? null} {name} /></span>
                <span class="name">{name}</span>
                <span class="muted">{t("artist.mix")}</span>
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if decades.length > 0}
      <section>
        {@render head(t("localMixes.decades"), t("localMixes.decadesNote"))}
        <PageLinkGrid items={decades} label={t("localMixes.decades")} decades open={(item) => () => open(item.api_path)} />
      </section>
    {/if}

    {#if genres.length > 0}
      <section>
        {@render head(t("localMixes.genres"), t("localMixes.genresNote"))}
        <PageLinkGrid items={genres} label={t("localMixes.genres")} open={(item) => () => open(item.api_path)} />
      </section>
    {/if}
  {/if}
</div>

<style>
  .mixes {
    container-type: inline-size;
    padding-inline: 24px;
  }
  .title-block {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .title-block h2 {
    margin: 0;
  }
  .summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0 6px;
    color: color-mix(in srgb, var(--text) 62%, transparent);
    font-size: 14px;
  }
  section {
    margin-bottom: 30px;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
    margin-bottom: 8px;
  }
  .head h3,
  .head p {
    margin: 0;
  }
  .head p {
    color: var(--text-muted);
    font-size: 13px;
  }
  /* The cards have 12px of their own around the cover for the hover wash: the grid runs that
     far out, so the covers line up with the headings. */
  .cards {
    --cols: 5;
    display: grid;
    grid-template-columns: repeat(var(--cols), minmax(0, 1fr));
    margin-inline: -12px;
  }
  .artists {
    --cols: 8;
    display: grid;
    grid-template-columns: repeat(var(--cols), minmax(0, 1fr));
    gap: 18px 14px;
    margin: 0;
    padding: 6px 0 0;
    list-style: none;
  }
  /* Columns by the page's own width: a query, not a script's count (the queue dock's glide
     measures the layout as it goes). */
  @container (min-width: 1240px) {
    .cards {
      --cols: 6;
    }
    .artists {
      --cols: 9;
    }
  }
  @container (max-width: 1000px) {
    .cards {
      --cols: 4;
    }
    .artists {
      --cols: 6;
    }
  }
  @container (max-width: 720px) {
    .cards {
      --cols: 3;
    }
    .artists {
      --cols: 4;
    }
  }
  @container (max-width: 480px) {
    .cards {
      --cols: 2;
    }
    .artists {
      --cols: 3;
    }
  }
  /* A mix that waits for plays: its place, dashed, and what it needs. */
  .waiting {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 12px;
    font-size: 12.5px;
  }
  .place {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 9px;
    aspect-ratio: 1;
    margin-bottom: 6px;
    padding: 12%;
    border: 1px dashed color-mix(in srgb, var(--text) 22%, transparent);
    border-radius: var(--radius-card);
    color: var(--text-muted);
    line-height: 1.4;
    text-align: center;
  }
  .waiting .name {
    font-size: 14px;
    font-weight: 500;
  }
  .artist {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    width: 100%;
    min-width: 0;
    color: var(--text);
    font-size: 12px;
    text-align: center;
  }
  .disc {
    display: block;
    width: 100%;
    aspect-ratio: 1;
    margin-bottom: 7px;
    overflow: hidden;
    border-radius: 50%;
    box-shadow:
      0 0 0 1px var(--line),
      var(--shadow-cover);
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .artist:hover .disc,
  .artist:focus-visible .disc {
    transform: translateY(-3px);
  }
  .artist .name {
    display: -webkit-box;
    max-width: 100%;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: 13.5px;
    font-weight: 500;
    line-height: 1.25;
  }
  .line {
    margin: 4px 0 0;
    color: var(--text-muted);
    font-size: 13.5px;
  }
  .link {
    color: var(--text);
    font: inherit;
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, var(--text) 30%, transparent);
    text-underline-offset: 3px;
  }
</style>
