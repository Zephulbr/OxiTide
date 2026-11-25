<script lang="ts">
  import type { LocalMixShelf as MixDto } from "../api";
  import { mixTitle } from "../mixTitle";
  import Icon from "./Icon.svelte";
  import MixMosaic from "./MixMosaic.svelte";
  import { t } from "../i18n.svelte";

  /// One of Local's mixes as a card on Home (V2-D15, M6 T45): the cover mosaic, the title
  /// the UI words from the mix's kind and parts, and the track count. The cover opens
  /// the mix page; the play button, which rises on hover or focus as the other Home
  /// cards' do, plays it. (The DTO is `LocalMixShelf` too; here it is `MixDto`.)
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
</script>

<div class="media carousel mix" role="group" aria-label={title}>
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
  /* The carousel card's box and hover behaviour (MediaCard's, without a tint). */
  .media {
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
      color-mix(in srgb, var(--accent) 24%, transparent),
      color-mix(in srgb, var(--accent) 10%, transparent) 42%,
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
    .play-glyph {
      forced-color-adjust: none;
      background: ButtonFace;
      color: ButtonText;
      border: 1px solid ButtonText;
    }
  }
</style>
