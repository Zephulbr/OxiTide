<script lang="ts">
  import type { FeedActivity } from "../api";
  import { groupActivities } from "../feed";
  import type { Nav } from "../nav.svelte";
  import { getCardActions } from "../cardActions";
  import { tidalDtoRef } from "../refs";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../i18n.svelte";

  /// Feed-only renderer: release activities grouped into date buckets, hanging
  /// off a vertical rail (one node per group). Each group is a grid of release
  /// covers; releases TIDAL reports unseen carry a "New" mark in the newest
  /// group only (this client never marks them seen). Cards open the album;
  /// inside a routed page (which provides card actions) the cover also carries
  /// the accent play button the other album cards have, which plays it.
  let { activities, nav }: { activities: FeedActivity[]; nav: Nav } = $props();

  const groups = $derived(groupActivities(activities, new Date()));
  const actions = getCardActions();
</script>

<div class="timeline">
  {#each groups as group (group.label)}
    <section class="group">
      <h3 class="group-head">
        <span class="node"></span>
        <span class="group-title">{group.label}</span>
        <span class="muted n tnum">{group.activities.length}</span>
      </h3>
      <ul class="cards pane">
        {#each group.activities as activity, i (`${activity.id}-${i}`)}
          <li>
            <button class="card" onclick={() => nav.goto({ name: "album", id: tidalDtoRef(activity.id) })}>
              <span class="art">
                <Cover uuid={activity.artwork} size={320} radius={0} alt="" />
                {#if !activity.seen && group.label === t("feed.group.new")}<span class="new">{t("feed.new")}</span>{/if}
              </span>
              <span class="title-line">
                <span class="title">{activity.title}</span>
                {#if activity.explicit}<span class="badge" title={t("table.explicit")}>{t("table.explicitBadge")}</span>{/if}
                {#if activity.hires}<span class="badge" title={t("feed.hires")}>{t("feed.hiresBadge")}</span>{/if}
              </span>
              <span class="sub">{activity.subtitle}</span>
            </button>
            {#if actions}
              <!-- A sibling of the card (buttons do not nest), laid over its cover. -->
              <span class="play-frame">
                <button
                  type="button"
                  class="play"
                  aria-label={t("card.play", { title: activity.title })}
                  title={t("menu.play")}
                  onclick={() => void actions.play({ kind: "album", id: tidalDtoRef(activity.id), title: activity.title })}
                >
                  <Icon name="play" size={18} />
                </button>
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/each}
</div>

<style>
  .timeline {
    position: relative;
  }
  /* The rail: one continuous hairline through every group. */
  .timeline::before {
    content: "";
    position: absolute;
    left: 12px;
    top: 12px;
    bottom: 12px;
    width: 1px;
    background: var(--line);
  }
  .group + .group {
    margin-top: 28px;
  }
  .group-head {
    display: grid;
    grid-template-columns: 24px auto auto 1fr;
    gap: 12px;
    align-items: center;
    margin: 0 0 6px;
    font-size: 15px;
    font-weight: 600;
  }
  .group-head::after {
    content: "";
    height: 1px;
    background: var(--line);
  }
  .group-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .n {
    font-size: 12.5px;
    font-weight: 500;
  }
  .node {
    position: relative;
    justify-self: center;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 5px color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 8px 16px;
    margin: 0;
    padding: 0 0 0 36px;
    list-style: none;
  }
  .cards li {
    position: relative;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 3px;
    width: 100%;
    min-width: 0;
    padding: 12px;
    border-radius: var(--radius-card);
    text-align: left;
    color: inherit;
  }
  /* On the item, not the card: the play button is the card's sibling, and
     pointing at it keeps the card lit. */
  li:hover .card {
    background: var(--surface-2);
  }
  .art {
    position: relative;
    display: block;
    margin-bottom: 6px;
    overflow: hidden;
    aspect-ratio: 1;
    border-radius: var(--radius-card);
    background: var(--surface-2);
  }
  .art :global(.cover) {
    width: 100%;
    height: 100%;
  }
  .art :global(img) {
    transition: transform var(--dur-state) var(--ease-enter);
  }
  li:hover .art :global(img) {
    transform: scale(1.03);
  }
  /* The cover's box (the card's 12px padding, square), so the play button sits
     at the cover's bottom-right whatever the column width. */
  .play-frame {
    position: absolute;
    top: 12px;
    left: 12px;
    right: 12px;
    aspect-ratio: 1;
    pointer-events: none;
  }
  /* Accent play button, as on the other album cards (MediaCard): rises from
     the cover's bottom-right corner on hover or keyboard focus. */
  .play {
    position: absolute;
    right: 8px;
    bottom: 8px;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 0 10px color-mix(in srgb, var(--accent) 40%, transparent);
    cursor: pointer;
    pointer-events: auto;
    opacity: 0;
    transform: translateY(8px);
    transition:
      opacity var(--dur-state) var(--ease-enter),
      transform var(--dur-state) var(--ease-enter);
  }
  li:hover .play,
  li:focus-within .play {
    opacity: 1;
    transform: none;
  }
  /* `li` in the selector: it outranks the hover reveal above. */
  li .play:hover {
    filter: brightness(1.08);
    transform: scale(1.06);
  }
  .play:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .new {
    position: absolute;
    top: 8px;
    left: 8px;
    padding: 3px 8px;
    border-radius: 99px;
    background: var(--accent);
    color: var(--on-accent);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .title-line {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    min-width: 0;
  }
  /* Release names run long ("… (Live in Budapest)"): two lines, then clip. */
  .title {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-weight: 500;
    line-height: 1.3;
    overflow: hidden;
  }
  .badge {
    margin-top: 2px;
  }
  .badge {
    flex: 0 0 auto;
    padding: 0 4px;
    border: 1px solid var(--line);
    border-radius: 4px;
    font-size: 10px;
    font-weight: 700;
    line-height: 15px;
    color: var(--text-muted);
  }
  .sub {
    font-size: 12.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
