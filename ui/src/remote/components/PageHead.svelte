<script lang="ts">
  import type { Snippet } from "svelte";
  import FavoriteHeart, { toggledFx, type HeartFx } from "../../lib/components/FavoriteHeart.svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import type { SheetItem } from "../actions.svelte";
  import { useRemote } from "../context";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import type { SongList } from "../songList.svelte";
  import Art from "./Art.svelte";
  import PageBar from "./PageBar.svelte";

  /// The head of a page that is not a tab: its bar (RM2-D8), then its cover, title and keys. It stands directly in
  /// `.page`, so that the bar stays for as long as the page goes.
  let {
    look = "plain",
    title,
    image = "",
    seed = null,
    note = "",
    text = "",
    by,
    list = null,
    second,
    more = [],
    favorite = null,
    onfavorite,
  }: {
    /// A cover in the middle, an artist's picture from edge to edge, or only the title.
    look?: "cover" | "picture" | "plain";
    title: string;
    image?: string;
    /// What the tapped link showed, until the page knows better.
    seed?: Seed | null;
    /// The small line under the title.
    note?: string;
    /// A few words of the page's own (a playlist's description).
    text?: string;
    /// Who it is by.
    by?: Snippet;
    /// What Play plays, and the menu adds.
    list?: SongList | null;
    /// What stands where Shuffle is otherwise.
    second?: { label: string; icon: "radio"; run: () => void };
    /// More for the menu.
    more?: SheetItem[];
    /// `null` hides the heart (no favorites for this kind).
    favorite?: boolean | null;
    onfavorite?: () => void;
  } = $props();

  const { actions } = useRemote();

  const name = $derived(title || (seed?.title ?? ""));
  const picture = $derived(image || (seed?.image ?? ""));
  const nothing = $derived(!list || list.shown.length === 0);

  let heading = $state<HTMLElement | null>(null);
  let keys = $state<HTMLElement | null>(null);
  let past = $state(false);
  let armed = $state(false);

  /// How far down the bar reaches.
  const BAR_PX = 62;
  // One word per crossing, nothing for a scroll in between.
  $effect(() => {
    if (!heading || typeof IntersectionObserver === "undefined") return;
    const [title, acts] = [heading, keys];
    const observer = new IntersectionObserver(
      (entries) => {
        // Under another page this one is scrolled along with it, which says nothing.
        const sheet = title.closest(".sheet");
        if (sheet && !sheet.classList.contains("top")) return;
        for (const { target, isIntersecting, boundingClientRect } of entries) {
          const gone = !isIntersecting && boundingClientRect.top < BAR_PX;
          if (target === title) past = gone;
          if (target === (acts ?? title)) armed = gone;
        }
      },
      { rootMargin: `-${BAR_PX}px 0px 0px 0px` },
    );
    observer.observe(title);
    if (acts) observer.observe(acts);
    return () => observer.disconnect();
  });

  const items = $derived.by<SheetItem[]>(() => [
    ...(list
      ? ([
          { label: t("menu.playNext"), icon: "skip-forward", disabled: nothing, run: () => list.withShown((rows) => actions.playNext(rows)) },
          { label: t("list.queueAll"), icon: "list-plus", disabled: nothing, run: () => list.withShown((rows) => actions.enqueue(rows)) },
          { label: t("list.playlistAll"), icon: "plus", disabled: nothing, run: () => list.withShown((rows) => actions.pickPlaylist(rows)) },
        ] satisfies SheetItem[])
      : []),
    ...more,
  ]);

  /// The heart's last toggle (the desktop's FavoriteHeart pops or breaks it).
  let heartFx = $state<HeartFx | null>(null);
</script>

<PageBar
  title={name}
  {past}
  {armed}
  sounding={list?.sounding}
  onplay={list && !nothing ? () => list.press() : undefined}
  onmenu={items.length > 0 ? () => (actions.sheet = { title: name, items }) : undefined}
/>

<header class="hero {look}">
  {#if look === "cover"}
    <div class="jacket" class:out={list?.on}>
      <!-- This one is on: its record is half out of the sleeve, turning. -->
      <div class="record" class:resting={!list?.sounding} aria-hidden="true">
        {#if list?.on && picture}<i class="disc" style:background-image={`url("${picture}")`}></i>{/if}
      </div>
      <div class="sleeve" data-cover style:background-image={seed?.image ? `url("${seed.image}")` : undefined}>
        <Art src={picture} size="100%" eager />
      </div>
    </div>
  {:else if look === "picture"}
    <div class="picture" class:blank={!picture} style:background-image={seed?.image ? `url("${seed.image}")` : undefined}>
      <Art src={picture} size="100%" eager />
    </div>
  {/if}
  <h1 bind:this={heading}>{name}</h1>
  {#if by}<p class="by">{@render by()}</p>{/if}
  {#if note}<p class="note muted">{note}</p>{/if}
  {#if text}<p class="text muted">{text}</p>{/if}
  {#if list}
    <div class="acts" bind:this={keys}>
      {#if second}
        <button class="key round" aria-label={second.label} title={second.label} onclick={second.run}>
          <Icon name={second.icon} size={22} />
        </button>
      {:else if look !== "plain"}
        {@render shuffle(list)}
      {/if}
      <button class="key primary play" disabled={nothing || list.preparing} onclick={() => list.press()}>
        <Icon name={list.sounding ? "pause" : "play"} size={20} />
        {list.sounding ? t("np.pause") : t("np.play")}
      </button>
      {#if look === "plain"}{@render shuffle(list)}{/if}
      {#if favorite !== null}
        <button
          class="key round heart"
          class:on={favorite}
          aria-pressed={favorite}
          aria-label={favorite ? t("np.unfavorite") : t("np.favorite")}
          onclick={() => {
            heartFx = toggledFx(heartFx, favorite === true);
            onfavorite?.();
          }}
        >
          <FavoriteHeart size={22} fx={heartFx} />
        </button>
      {:else if look !== "plain"}
        <!-- Play stays in the middle. -->
        <span class="round"></span>
      {/if}
    </div>
    <p class="wait muted" role="status">{list.preparing ? t("list.loadingAll") : ""}</p>
  {/if}
</header>

{#snippet shuffle(list: SongList)}
  <button class="key round" aria-label={t("np.shuffle")} disabled={nothing || list.preparing} onclick={() => list.playAll(true)}>
    <Icon name="shuffle" size={21} />
  </button>
{/snippet}

<style>
  .hero {
    margin-top: -40px;
    padding-bottom: 6px;
    text-align: center;
  }
  .jacket {
    position: relative;
    width: 52%;
    max-width: 216px;
    aspect-ratio: 1;
    margin: 0 auto 18px;
    transition: transform 0.6s cubic-bezier(0.4, 0, 0.1, 1);
  }
  .sleeve {
    position: relative;
    width: 100%;
    height: 100%;
    border-radius: 12px;
    background: var(--surface-2) center / cover;
    box-shadow:
      0 1px 3px rgb(var(--drop-ink) / 0.4),
      0 16px 34px rgb(var(--drop-ink) / 0.42);
  }
  .sleeve :global(.art) {
    display: grid;
    border-radius: inherit;
    background: none;
  }
  .record {
    position: absolute;
    inset: 2.5%;
    border-radius: 50%;
    opacity: 0;
    transition:
      transform 0.6s cubic-bezier(0.4, 0, 0.1, 1),
      opacity 0.2s linear 0.3s;
  }
  .out {
    transform: translateX(-12%);
  }
  .out .record {
    opacity: 1;
    transform: translateX(32%);
    box-shadow: 0 10px 24px rgb(var(--drop-ink) / 0.42);
    transition:
      transform 0.6s cubic-bezier(0.4, 0, 0.1, 1),
      opacity 0.1s linear;
  }
  .disc {
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: center / cover;
    animation: turn 12s linear infinite;
  }
  .disc::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background:
      radial-gradient(circle, var(--bg) 0 11.6%, var(--quality-tier) 12% 13.4%, transparent 13.8%),
      repeating-radial-gradient(circle, rgb(0 0 0 / 0.24) 0 1px, transparent 1px 4px);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .resting .disc {
    animation-play-state: paused;
  }
  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
  h1 {
    min-height: 1.15em;
    font-size: 26px;
    line-height: 1.15;
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
  }
  .by {
    display: inline-flex;
    flex-wrap: wrap;
    justify-content: center;
    align-items: center;
    column-gap: 0.3em;
    min-height: 36px;
    font-size: 16px;
    font-weight: 650;
    color: var(--accent);
  }
  .by :global(a) {
    display: inline-flex;
    align-items: center;
    min-height: 36px;
    text-align: center;
  }
  .note,
  .text {
    font-size: 13px;
  }
  .text {
    display: -webkit-box;
    max-width: 44ch;
    margin: 6px auto 0;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .acts {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 14px;
    margin-top: 16px;
  }
  .acts .round {
    flex: none;
    width: 48px;
    height: 48px;
  }
  .play {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: 148px;
    height: 52px;
    padding: 0 26px 0 20px;
    border-radius: 999px;
    font-size: 16px;
    font-weight: 750;
  }
  .play :global(svg path),
  .play :global(svg polygon),
  .play :global(svg rect) {
    fill: currentColor;
  }
  .play:focus-visible {
    border-radius: 999px;
  }
  .heart.on {
    color: var(--accent);
  }
  .heart.on :global(svg path) {
    fill: currentColor;
  }
  .wait {
    min-height: 18px;
    margin-top: 6px;
    font-size: 12px;
  }

  /* An artist's picture runs to the edges and fades into the page. */
  .hero.picture {
    margin: calc(-60px - env(safe-area-inset-top)) calc(-1 * var(--remote-gutter)) 0;
    padding: 0 var(--remote-gutter) 6px;
  }
  div.picture {
    height: calc(330px + env(safe-area-inset-top));
    margin: 0 calc(-1 * var(--remote-gutter));
    background: 50% 22% / cover;
    -webkit-mask: linear-gradient(#000 45%, transparent);
    mask: linear-gradient(#000 45%, transparent);
  }
  div.picture.blank {
    height: 176px;
  }
  div.picture :global(.art) {
    display: grid;
    height: 100% !important;
    border-radius: 0;
    background: none;
  }
  div.picture :global(img) {
    object-position: 50% 22%;
  }
  .hero.picture h1 {
    position: relative;
    margin-top: -74px;
    font-size: 36px;
  }

  .hero.plain {
    margin-top: 0;
    padding-top: 12px;
    text-align: left;
  }
  .plain h1 {
    font-size: 30px;
  }
  .plain .acts {
    justify-content: flex-start;
  }
  .plain .text {
    margin-inline: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .jacket,
    .record,
    .out .record {
      transition: none;
    }
    .disc {
      animation: none;
    }
  }
</style>
