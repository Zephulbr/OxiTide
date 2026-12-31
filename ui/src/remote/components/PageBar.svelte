<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { useRemote } from "../context";
  import { t } from "../i18n.svelte";

  /// The top of a page that is not a tab (RM2-D8): the way back on one piece of glass, the page's keys on another.
  /// Once the page's own title has gone up under them it stands between the two, and once its Play key has, Play
  /// comes out of the right one. `PageHead` says when.
  let {
    title,
    past = false,
    armed = false,
    sounding = false,
    onplay,
    onmenu,
  }: {
    title: string;
    past?: boolean;
    armed?: boolean;
    sounding?: boolean;
    onplay?: () => void;
    onmenu?: () => void;
  } = $props();

  const { actions } = useRemote();
</script>

<div class="bar" class:past class:armed={armed && !!onplay}>
  <i class="shade"></i>
  <span class="piece glass">
    <button class="icon-btn back" aria-label={t("common.back")} onclick={() => actions.back()}>
      <Icon name="chevron-left" size={24} />
    </button>
  </span>
  <!-- The heading itself says it to a screen reader. -->
  <strong class="name ellipsis" aria-hidden="true">{title}</strong>
  {#if onmenu}
    <span class="piece glass end">
      {#if onplay}
        <button
          class="key primary round play"
          inert={!armed}
          aria-label={sounding ? t("np.pause") : t("common.playNamed", { title })}
          onclick={onplay}
        >
          <Icon name={sounding ? "pause" : "play"} size={20} />
        </button>
      {/if}
      <button class="icon-btn more" aria-label={t("row.more", { title })} onclick={onmenu}>
        <Icon name="ellipsis" size={22} />
      </button>
    </span>
  {:else}
    <span class="none"></span>
  {/if}
</div>

<style>
  .bar {
    position: sticky;
    top: calc(8px + env(safe-area-inset-top) + var(--banner, 0px));
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 12px;
    height: 52px;
    margin: -4px -6px 0;
    /* Between the two pieces the page is what a finger meets. */
    pointer-events: none;
  }
  .shade {
    position: absolute;
    inset: calc(-8px - env(safe-area-inset-top)) -10px -26px;
    z-index: -1;
    /* Dense as far down as the title goes: a song's title under it must not be read through it. */
    background: linear-gradient(
      color-mix(in srgb, var(--bg) 97%, transparent) 50%,
      color-mix(in srgb, var(--bg) 62%, transparent) 72%,
      transparent
    );
    opacity: 0;
    transition: opacity var(--dur-state) var(--ease-enter);
  }
  .past .shade {
    opacity: 1;
  }
  .piece {
    --fill: color-mix(in srgb, var(--accent) 6%, var(--glass-fill));
    --spot: 26px;
    position: relative;
    flex: none;
    width: 52px;
    height: 52px;
    border-radius: 999px;
    pointer-events: auto;
  }
  .none {
    flex: none;
    width: 52px;
  }
  .piece .icon-btn {
    position: absolute;
    right: 0;
    top: 0;
    width: 50px;
    height: 50px;
    color: var(--text);
  }
  .end {
    transition: width 0.24s cubic-bezier(0.2, 0.7, 0.3, 1);
  }
  .armed .end {
    width: 98px;
  }
  .play {
    position: absolute;
    left: 4px;
    top: 4px;
    width: 42px !important;
    height: 42px !important;
    opacity: 0;
    scale: 0.6;
    transition:
      opacity var(--dur-state) var(--ease-enter),
      scale 0.24s cubic-bezier(0.2, 0.7, 0.3, 1);
  }
  .armed .play {
    opacity: 1;
    scale: 1;
  }
  .play :global(svg path),
  .play :global(svg polygon),
  .play :global(svg rect) {
    fill: currentColor;
  }
  .name {
    flex: 1;
    min-width: 0;
    text-align: center;
    font-size: 16px;
    font-weight: 700;
    letter-spacing: -0.01em;
    opacity: 0;
    translate: 0 8px;
    transition:
      opacity var(--dur-state) var(--ease-enter),
      translate 0.24s cubic-bezier(0.2, 0.7, 0.3, 1);
  }
  .past .name {
    opacity: 1;
    translate: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .end,
    .play,
    .name {
      transition: none;
    }
  }
</style>
