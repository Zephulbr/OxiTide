<script lang="ts">
  import type { KnownFormat, Quality } from "../../../api";
  import { rowQualityBadge } from "../../../localFormat";
  import type { QualityDisplay } from "../../../quality";
  import type { TrackRow } from "../../../rows";

  /// Three rows of a track list at their real size, the first one playing: the height comes from
  /// the density's own token, and the badges from the lists' own function, so the picture cannot
  /// drift from them. Bars stand in for the titles.
  let { separators, quality }: { separators: boolean; quality: QualityDisplay } = $props();

  const MAX: KnownFormat = { id: "1", tier: "max", bit_depth: 24, sample_rate: 96_000 };
  const sample = (id: number, quality: Quality): TrackRow => ({
    track: `tidal:${id}`,
    title: "",
    artist: "",
    duration_secs: 0,
    available: true,
    quality,
  });
  const ROWS = [
    { row: sample(1, "max"), known: MAX, width: "70%" },
    { row: sample(2, "lossless"), known: undefined, width: "88%" },
    { row: sample(3, "lossless"), known: undefined, width: "54%" },
  ];
</script>

<span class="list" class:separators>
  {#each ROWS as { row, known, width }, i (row.track)}
    {@const badge = rowQualityBadge(row, quality, known)}
    <span class="row" class:playing={i === 0}>
      <span class="cover"></span>
      <span class="title"><span style:width></span></span>
      {#if badge}
        {#if badge.word !== null}
          <span class="badge word" class:max={badge.level === "max"}>{badge.word}</span>
        {:else}
          <span class="badge numbers"><span>{badge.rate}</span><span>{badge.depth}</span></span>
        {/if}
      {/if}
    </span>
  {/each}
</span>

<style>
  .list,
  .row,
  .cover,
  .title,
  .title > span {
    display: block;
  }
  /* The tallest density's height is kept, so nothing under the picture moves. */
  .list {
    display: grid;
    align-content: center;
    min-height: 138px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: var(--row-height);
    padding-right: 10px;
    border-bottom: 1px solid transparent;
  }
  .separators .row:not(:last-child) {
    border-bottom-color: var(--line);
  }
  .row.playing {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .cover {
    flex: none;
    width: calc(var(--row-height) - 1px);
    height: calc(var(--row-height) - 1px);
    background: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--accent) 35%, var(--bg)));
  }
  .row:nth-child(2) .cover {
    background: linear-gradient(135deg, var(--quality-tier), color-mix(in srgb, var(--quality-tier) 30%, var(--bg)));
  }
  .row:nth-child(3) .cover {
    background: linear-gradient(135deg, var(--text-muted), color-mix(in srgb, var(--text-muted) 30%, var(--bg)));
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  .title > span {
    height: 8px;
    border-radius: 3px;
    background: var(--text);
    opacity: 0.75;
  }
  .playing .title > span {
    background: var(--accent);
    opacity: 1;
  }
  /* The lists' badge (TrackTable): a word in a box outlined for Max, or the bare numbers. */
  .badge {
    flex: none;
    color: var(--quality-tier);
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    letter-spacing: 0.02em;
    white-space: nowrap;
  }
  .word {
    padding: 1px 6px;
    border: 1px solid transparent;
    border-radius: 6px;
  }
  .word.max {
    border-color: currentColor;
  }
  .numbers {
    display: inline-flex;
    gap: 0.6em;
    letter-spacing: 0;
  }
</style>