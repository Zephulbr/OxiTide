<script lang="ts">
  import { untrack } from "svelte";
  import type { LocalMixShelf as MixDto } from "../api";
  import { appearance } from "../appearance.svelte";
  import { commonTint, coverTint } from "../coverTint";
  import { mixTitle } from "../mixTitle";
  import Icon from "./Icon.svelte";
  import MixMosaic from "./MixMosaic.svelte";
  import { t } from "../i18n.svelte";

  /// One of Local's mixes as a card on Home (V2-D15, M6 T45): the cover mosaic, the title
  /// the UI words from the mix's kind and parts, and the track count. The cover opens
  /// the mix page; the play button, which rises on hover or focus as the other Home
  /// cards' do, plays it. The hover tint is the most common colour of the mosaic's covers
  /// (T47). (The DTO is `LocalMixShelf` too; here it is `MixDto`.)
  let {
    shelf,
    onopen,
    onplay,
  }: {
    shelf: MixDto;
    onopen: () => void;
    onplay: () => void;
  } = $props();

  const title = $derived(mixTitle(shelf));

  /// The mosaic shows the first four covers, so the tint is read from the same ones.
  const covers = $derived(shelf.covers.slice(0, 4));
  /// What a tint belongs to: other covers or the other theme ask again.
  const tintKey = $derived([appearance.resolvedTheme, ...covers].join("|"));
  let found = $state<{ key: string; color: string; complete: boolean } | null>(null);
  const tint = $derived(found?.key === tintKey ? found.color : null);
  let el = $state<HTMLElement | null>(null);
  let visible = $state(false);

  /// Asks for the covers' colours, through the same cache and queue as `MediaCard`. The
  /// tint is set once all have answered; a hover asks again while one could not be read.
  function warm(urgent: boolean) {
    const key = tintKey;
    if (covers.length === 0 || (found?.key === key && found.complete)) return;
    const theme = appearance.resolvedTheme;
    void Promise.all(covers.map((art) => coverTint(art, theme, { urgent, local: true }))).then((colors) => {
      const color = commonTint(colors);
      if (color && key === tintKey) found = { key, color, complete: colors.every((c) => c !== null) };
    });
  }

  $effect(() => {
    const node = el;
    if (!node || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        visible = true;
        observer.disconnect();
      },
      { rootMargin: "120px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  });

  // Prefetch once visible; again when the covers or the theme change.
  $effect(() => {
    void tintKey;
    if (visible) untrack(() => warm(false));
  });
</script>

<div
  class="media carousel mix"
  role="group"
  aria-label={title}
  style:--card-tint={tint ?? undefined}
  bind:this={el}
  onpointerenter={() => warm(true)}
  onfocusin={() => warm(true)}
>
  <span class="art">
    <button type="button" class="cover-hit" aria-label={t("card.open", { title })} onclick={onopen}>
      <span class="art-clip"><MixMosaic covers={shelf.covers} /></span>
    </button>
    <button
      type="button"
      class="play-glyph"
      aria-label={t("card.play", { title })}
      title={t("menu.play")}
      onclick={onplay}
    >
      <Icon name="play" size={18} />
    </button>
  </span>
  <span class="text">
    <span class="title">{title}</span>
    <span class="sub muted">{t("common.trackCount", { count: shelf.track_count })}</span>
  </span>
</div>

<style>
  /* The carousel card's box, hover behaviour and tint (MediaCard's). */
  .media {
    /* The covers' colour; the accent until it is known, and when none can be read. */
    --card-tint: var(--accent);
    transition: --card-tint var(--dur-view) var(--ease-in-out);
    position: relative;
    isolation: isolate;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    padding: 12px;
    border-radius: var(--radius-card);
    text-align: left;
    color: inherit;
  }
  .carousel {
    width: 210px;
    flex: 0 0 auto;
    scroll-snap-align: start;
  }
  .media::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    background: linear-gradient(
      180deg,
      color-mix(in srgb, var(--card-tint) 34%, transparent),
      color-mix(in srgb, var(--card-tint) 15%, transparent) 42%,
      transparent 82%
    );
    opacity: 0;
    transform: scale(1, 0.55);
    transform-origin: top;
    transition:
      opacity var(--dur-state) var(--ease-enter),
      transform var(--dur-view) var(--ease-enter);
    pointer-events: none;
  }
  .media:hover::before,
  .media:focus-within::before {
    opacity: 1;
    transform: none;
  }
  .art {
    position: relative;
    display: block;
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .media:hover .art,
  .media:focus-within .art {
    transform: translateY(-3px);
  }
  .art-clip {
    display: block;
    overflow: hidden;
    border-radius: var(--radius-card);
    background: var(--surface-2);
    box-shadow: 0 0 0 1px var(--line), var(--shadow-cover);
  }
  .cover-hit {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    border-radius: var(--radius-card);
    background: none;
    color: inherit;
    cursor: pointer;
  }
  .cover-hit:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .play-glyph {
    position: absolute;
    right: 8px;
    bottom: 8px;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 0 10px color-mix(in srgb, var(--accent) 40%, transparent);
    opacity: 0;
    transform: translateY(8px);
    cursor: pointer;
    transition:
      opacity var(--dur-state) var(--ease-enter),
      transform var(--dur-state) var(--ease-enter);
  }
  .media:hover .play-glyph,
  .media:focus-within .play-glyph {
    opacity: 1;
    transform: none;
  }
  .play-glyph:hover {
    filter: brightness(1.08);
    transform: scale(1.06);
  }
  .play-glyph:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .title {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (forced-colors: active) {
    /* Windows contrast themes (A-3): cover tints go. */
    .media::before {
      display: none;
    }
    .play-glyph {
      forced-color-adjust: none;
      background: ButtonFace;
      color: ButtonText;
      border: 1px solid ButtonText;
    }
  }
</style>
