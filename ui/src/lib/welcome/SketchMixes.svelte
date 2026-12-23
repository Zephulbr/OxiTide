<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { appearance } from "../appearance.svelte";
  import type { LocalSoundMixBand } from "../api";
  import { t, type MessageKey } from "../i18n.svelte";
  import DetailAction from "../components/DetailAction.svelte";
  import FlowCover from "../components/FlowCover.svelte";
  import Icon from "../components/Icon.svelte";
  import { createCues } from "./cues";
  import type { SketchProps, Target } from "./features";
  import SketchSidebar from "./SketchSidebar.svelte";
  import WelcomeArt, { type WelcomeArtId } from "./WelcomeArt.svelte";

  /// Local's Mixes, for "Mixes": the sidebar with its page under Local, and beside it, under the
  /// words, that page's cards. A card opens the mix as its own page heads it, with *Save as
  /// playlist*, which puts the playlist into the sidebar.
  let { cue, onstep, onpoint, onacted }: SketchProps = $props();

  interface SketchMix {
    title: MessageKey;
    /// A decade's title takes its year.
    decade?: string;
    count: number;
    /// A flow is a landscape of waves; every other mix is a mosaic of its covers (`MixCover`).
    band?: LocalSoundMixBand;
    /// Its covers today, and with the next day's picks.
    days: readonly [readonly WelcomeArtId[], readonly WelcomeArtId[]];
  }
  const MIXES: readonly SketchMix[] = [
    { title: "local.mix.title.onRepeat", count: 32, days: [["ripple", "peaks", "sun", "stripes"], ["moon", "ripple", "dots", "peaks"]] },
    { title: "local.mix.title.flowLively", count: 50, band: "lively", days: [["dots", "sun", "steps"], ["stripes", "overlap", "moon"]] },
    { title: "local.mix.title.decade", decade: "1990", count: 64, days: [["steps", "overlap", "dots", "moon"], ["sun", "stripes", "steps", "overlap"]] },
    { title: "local.mix.title.flowCalm", count: 41, band: "calm", days: [["moon", "peaks", "overlap"], ["dots", "ripple", "sun"]] },
  ];

  let root = $state<HTMLElement | null>(null);
  /// The Mixes page is open; with `mix`, one of its mixes is.
  let open = $state(false);
  let mix = $state<number | null>(null);
  let day = $state<0 | 1>(0);
  /// The mix that has been saved: the sidebar has it as a playlist.
  let kept = $state<number | null>(null);
  const page = $derived({
    open,
    kept: kept === null ? null : { name: MIXES[kept].title, decade: MIXES[kept].decade, count: MIXES[kept].count },
    onopen: openPage,
  });

  const nameOf = (entry: SketchMix) => t(entry.title, entry.decade ? { decade: entry.decade } : undefined);

  const cues = createCues(() => appearance.reducedMotion);
  onDestroy(cues.clear);

  const part = (selector: string, options: Omit<Target, "el"> = {}): Target => ({
    el: () => root?.querySelector(selector),
    ...options,
  });
  const ROW = part("[data-part=mixes]");
  const CARDS = part("[data-part=cards]", { arrival: "under", radius: 14 });
  const SAVE = part("[data-part=save]", { arrival: "above" });

  async function show(target: Target) {
    await tick();
    onpoint(target);
  }

  const ACTS: readonly ((act: boolean) => void)[] = [
    (act) => {
      mix = null;
      kept = null;
      if (act) {
        open = false;
        day = 0;
        cues.after(800, () => (open = true));
      }
      void show(ROW);
    },
    (act) => {
      open = true;
      mix = null;
      kept = null;
      if (act) {
        day = 0;
        cues.after(900, () => (day = 1));
      }
      void show(CARDS);
    },
    (act) => {
      open = true;
      if (act) {
        mix = 0;
        kept = null;
        cues.after(1000, () => (kept = 0));
      }
      void show(SAVE);
    },
  ];

  $effect(() => {
    const { step, act } = cue;
    untrack(() => {
      cues.clear();
      const run = ACTS[step];
      if (!run) return;
      run(act);
      if (act) cues.whenDone(onacted);
    });
  });

  // Everything lit works: the sidebar's row, the cards and Save as playlist.
  function openPage() {
    cues.clear();
    open = true;
    onstep(0);
  }
  function openMix(index: number) {
    cues.clear();
    mix = index;
    kept = null;
    onstep(2);
  }
  function save() {
    cues.clear();
    kept = mix;
    onstep(2);
  }
</script>

{#snippet cover(entry: SketchMix)}
  <span class="cover">
    {#if entry.band}<FlowCover band={entry.band} covers={[]} />{/if}
    {#key day}
      <span class={entry.band ? "minis" : "mosaic"}>
        {#each entry.days[day] as id (id)}<span class="tile"><WelcomeArt {id} /></span>{/each}
      </span>
    {/key}
  </span>
{/snippet}

<div class="sketch-mixes" bind:this={root} role="group" aria-label={t("welcome.practice")}>
  <!-- It only shows what this page tells it: the steps are acted out here. -->
  <SketchSidebar feature="mixes" cue={{ step: -1, act: false }} {onstep} {onpoint} {onacted} mixes={page} />

  {#if open && mix === null}
    <div class="cards" data-part="cards">
      {#each MIXES as entry, i (entry.title)}
        <button class="card" style:--turn="{i * 70}ms" onclick={() => openMix(i)}>
          {@render cover(entry)}
          <span class="name">{nameOf(entry)}</span>
          <span class="count">{t("common.trackCount", { count: entry.count })}</span>
        </button>
      {/each}
    </div>
  {:else if open && mix !== null}
    {@const entry = MIXES[mix]}
    <!-- The mix's page (`DetailHeader`), at a card's size; Play and Shuffle are their icons. -->
    <div class="head">
      {@render cover(entry)}
      <span class="kicker">{t("route.mix")}</span>
      <div class="about">
        <span class="stats">{t("common.trackCount", { count: entry.count })}</span>
        <strong>{nameOf(entry)}</strong>
        <span class="transport resting" aria-hidden="true">
          <span class="play"><Icon name="play" size={18} /></span>
          <span class="shuffle"><Icon name="shuffle" size={18} /></span>
        </span>
      </div>
      <span class="save" data-part="save"><DetailAction icon="list-plus" label={t("local.mix.saveAsPlaylist")} onclick={save} /></span>
    </div>
  {/if}
</div>

<style>
  .sketch-mixes {
    display: contents;
  }
  /* The page's lower part, where the words leave room for it. `--shelf` is its height, which they
     keep clear (`Welcome.svelte`). */
  .cards,
  .head {
    position: absolute;
    right: var(--edge);
    bottom: var(--shelf-bottom);
    left: var(--words-start);
    height: var(--shelf);
  }
  /* Past the words' edge by its own padding, so the covers line up with them and the ring keeps clear. */
  .cards {
    right: calc(var(--edge) - 9px);
    bottom: calc(var(--shelf-bottom) - 9px);
    left: calc(var(--words-start) - 9px);
    height: calc(var(--shelf) + 18px);
    padding: 9px;
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 16px;
  }
  .card {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 0;
    text-align: left;
    animation: card-in 420ms var(--ease-enter) var(--turn) backwards;
  }
  @keyframes card-in {
    from {
      opacity: 0;
      transform: translateY(16px);
    }
  }
  .cover {
    position: relative;
    display: block;
    flex: none;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: var(--radius-card);
    background: var(--surface-2);
    box-shadow:
      0 0 0 1px var(--line),
      var(--shadow-cover);
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .card:hover .cover {
    transform: translateY(-3px);
  }
  .mosaic {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
    gap: 1px;
    background: var(--line);
  }
  /* As FlowCover sets its own. */
  .minis {
    position: absolute;
    bottom: 6.5%;
    left: 6.5%;
    display: flex;
    width: 47%;
  }
  .minis .tile {
    flex: 0 0 40%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: 5px;
    box-shadow:
      0 0 0 1.5px rgb(20 20 20 / 0.7),
      0 2px 5px rgb(0 0 0 / 0.45);
  }
  .minis .tile + .tile {
    margin-left: -10%;
  }
  .tile {
    display: block;
    min-width: 0;
    min-height: 0;
    animation: tile-in 420ms var(--ease-enter) var(--turn, 0ms) backwards;
  }
  @keyframes tile-in {
    from {
      opacity: 0;
      transform: scale(0.82);
    }
  }
  .name,
  .count {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    margin-top: 8px;
    font-size: 14px;
    font-weight: 600;
    line-height: 1.35;
  }
  .count {
    color: var(--text-muted);
    font-size: 12px;
    line-height: 1.35;
  }

  .head {
    display: flex;
    align-items: flex-end;
    gap: 14px;
  }
  .head .cover {
    width: auto;
    height: 100%;
  }
  .kicker {
    align-self: center;
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.16em;
    line-height: 1;
    text-transform: uppercase;
    white-space: nowrap;
    writing-mode: vertical-rl;
  }
  .about {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    animation: card-in 420ms var(--ease-enter) backwards;
  }
  .stats {
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.1em;
    text-transform: uppercase;
  }
  .about strong {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    padding-bottom: 0.12em; /* the clamp would cut a descender */
    font-size: 28px;
    font-weight: 750;
    line-height: 1.15;
  }
  .transport {
    display: flex;
    gap: 8px;
    margin-top: 8px;
  }
  .transport.resting {
    opacity: 0.38;
  }
  .play,
  .shuffle {
    display: grid;
    place-items: center;
    width: 56px;
    height: 40px;
    border-radius: var(--radius-control);
  }
  .play {
    background: var(--accent);
    color: var(--on-accent);
  }
  .play :global(svg) {
    fill: currentColor;
  }
  .shuffle {
    background: var(--surface-key);
    box-shadow: var(--shadow-raised);
  }
  .save {
    flex: none;
    max-width: 140px; /* a long label takes a second line, not the title's room */
    animation: card-in 420ms var(--ease-enter) 90ms backwards;
  }
  .save :global(.action) {
    color: var(--text);
    line-height: 1.3;
  }

  @container welcome (width < 860px) {
    .cards {
      gap: 14px;
    }
    .cards .name {
      margin-top: 6px;
      font-size: 12.5px;
    }
    .head {
      gap: 12px;
    }
    .cards .count,
    .kicker,
    .stats {
      display: none;
    }
    .about strong {
      font-size: 19px;
    }
    .play,
    .shuffle {
      width: 44px;
      height: 36px;
    }
    .save {
      max-width: 118px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .card,
    .tile,
    .about,
    .save {
      animation: none;
    }
  }
</style>
