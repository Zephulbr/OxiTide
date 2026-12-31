<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { formatDuration } from "../../lib/format";
  import { useRemote } from "../context";
  import { art, type RowTrack } from "../convert";
  import { SWIPES } from "../gestures";
  import { t } from "../i18n.svelte";
  import { song } from "../songs";
  import Art from "./Art.svelte";

  /// A song, from edge to edge (RM2-D15, D23). A tap plays it, holding it or the dots open its menu, and pulled to
  /// the right it plays next.
  let {
    track,
    index = 0,
    number = null,
    onplay,
  }: {
    track: RowTrack;
    /// Position in the list: the first rows rise in one after another.
    index?: number;
    /// Album track number instead of artwork.
    number?: number | null;
    onplay: () => void;
  } = $props();

  const { actions, store } = useRemote();
  const active = $derived(track.trackId === store.state?.current?.trackId);
  const sounding = $derived(active && store.state?.playing === true);

  /// How far a finger has pulled it (px).
  let pulled = $state(0);
  let held = $state(false);
  /// Further than it counts, the row gives only a little.
  const FREE_PX = 100;
  const shift = $derived(pulled < FREE_PX ? pulled : FREE_PX + (pulled - FREE_PX) * 0.25);

  const menu = () => actions.openTrack(track);
</script>

<div
  class="row"
  class:active
  class:unavailable={track.available === false}
  style:--delay={`${index < 16 ? index * 24 : 0}ms`}
  use:song={{
    menu,
    pull: (dx) => {
      held = true;
      pulled = Math.max(0, dx);
    },
    drop: (through) => {
      held = false;
      pulled = 0;
      if (through) void actions.playNext([track]);
    },
  }}
>
  {#if pulled > 0}
    <span class="add" class:far={pulled >= SWIPES.add.far} style:opacity={Math.min(1, pulled / 70)} aria-hidden="true">
      <Icon name="list-plus" size={20} />
      {t("menu.playNext")}
    </span>
  {/if}
  <div class="in" class:held style:transform={pulled > 0 ? `translateX(${shift.toFixed(1)}px)` : undefined}>
    <button
      class="main"
      onclick={onplay}
      aria-label={t("row.play", { title: track.title, artist: track.artist })}
      aria-current={active ? "true" : undefined}
    >
      {#if number !== null}
        <span class="num muted">
          {#if active}{@render record()}{:else}{number}{/if}
        </span>
      {:else}
        <span class="cover">
          <Art src={art(track.cover, 80)} size={44} />
          {#if active}<span class="over">{@render record()}</span>{/if}
        </span>
      {/if}
      <span class="text">
        <span class="title ellipsis">{track.title}</span>
        <span class="sub muted">
          {#if track.explicit}<span class="badge">{t("np.explicitBadge")}</span>{/if}
          <span class="ellipsis">{track.artist}</span>
          {#if track.available === false}<span class="away">· {t("row.unavailable")}</span>{/if}
        </span>
      </span>
      {#if number !== null && track.duration > 0}
        <span class="time muted">{formatDuration(track.duration)}</span>
      {/if}
    </button>
    <button class="icon-btn" onclick={menu} aria-label={t("row.more", { title: track.title })}>
      <Icon name="ellipsis" size={20} />
    </button>
  </div>
</div>

{#snippet record()}
  <svg class="record" class:sounding viewBox="0 0 24 24" aria-hidden="true">
    <circle cx="12" cy="12" r="11" />
    <circle class="groove" cx="12" cy="12" r="8.4" />
    <circle class="groove" cx="12" cy="12" r="6" />
    <path d="M12 3.6A8.4 8.4 0 0 1 18 6.1M12 20.4A8.4 8.4 0 0 1 6 17.9" />
    <circle class="hole" cx="12" cy="12" r="2.6" />
  </svg>
{/snippet}

<style>
  .row {
    position: relative;
    margin: 0 calc(-1 * var(--remote-gutter));
    /* Not `hidden`: that would be a box of its own to scroll, under a finger that wants the page. */
    overflow: clip;
    animation: row-in var(--dur-view) var(--ease-enter) both;
    animation-delay: var(--delay, 0ms);
  }
  @keyframes row-in {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
  .add {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding-left: 20px;
    font-size: 14px;
    font-weight: 650;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
  }
  .add.far {
    background: color-mix(in srgb, var(--accent) 30%, transparent);
  }
  .in {
    position: relative;
    display: flex;
    align-items: center;
    height: calc(60px + 20px * var(--large, 0));
    padding: 0 8px 0 var(--remote-gutter);
    transition: transform 0.24s cubic-bezier(0.2, 0.7, 0.3, 1);
  }
  .in.held {
    transition: none;
  }
  .main {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
  }
  .main:active {
    opacity: 0.7;
  }
  .main:focus-visible {
    outline-offset: -3px;
  }
  /* A Local track whose drive is away: dimmed, and its label says why. */
  .unavailable .main {
    opacity: 0.5;
  }
  .cover {
    position: relative;
    display: grid;
    flex: none;
  }
  .cover :global(.art) {
    border-radius: 8px;
  }
  .over {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    border-radius: 8px;
    background: color-mix(in srgb, var(--bg) 58%, transparent);
  }
  .num {
    flex: none;
    display: grid;
    place-items: center;
    width: 26px;
    font-variant-numeric: tabular-nums;
  }
  /* The record of what plays. */
  .record {
    width: 22px;
    height: 22px;
    fill: var(--accent);
  }
  .record.sounding {
    animation: turn 4s linear infinite;
  }
  .record .groove {
    fill: none;
    stroke: color-mix(in srgb, var(--bg) 42%, transparent);
    stroke-width: 0.8;
  }
  .record path {
    fill: none;
    stroke: color-mix(in srgb, var(--text) 66%, transparent);
    stroke-width: 1.6;
    stroke-linecap: round;
  }
  .record .hole {
    fill: var(--bg);
  }
  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.35;
  }
  .title {
    font-weight: 600;
  }
  .active .title {
    color: var(--accent);
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 13px;
  }
  .badge {
    flex: none;
    font-size: 9px;
    padding: 0 4px;
  }
  .away {
    flex: none;
  }
  .time {
    flex: none;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  @media (prefers-reduced-motion: reduce) {
    .in {
      transition: none;
    }
    .record.sounding {
      animation: none;
    }
  }
</style>
