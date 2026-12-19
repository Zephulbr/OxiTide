<script lang="ts">
  import { appearance } from "../appearance.svelte";
  import NowPlayingMark from "./NowPlayingMark.svelte";

  /// The record at the end of the sidebar's playing playlist row (2026-12-19), and the same
  /// record in Settings' preview of it: only its left half shows, its centre on the row's edge,
  /// fading out toward that edge the way a card cut at Home's carousel edge does, so it reads as
  /// a record going past the edge. Settings picks its size and fade (`appearance.sidebarRecord*`).
  /// The host row sets `--tree-thumb` (its cover's height) and `--row-pad` (its padding).
  let { playing }: { playing: boolean } = $props();
</script>

<span
  class="row-mark"
  class:medium={appearance.sidebarRecordSize === "medium"}
  class:held={appearance.sidebarRecordFade === "medium"}
  aria-hidden="true"
><NowPlayingMark {playing} size="var(--record)" /></span>

<style>
  /* Large is the cover's height (it follows the density), Medium 30px. The box is half the
     record wide and reaches through the row's padding, so the record's centre is the row's
     edge; the long fade runs across the whole half, the medium one keeps its first 35% solid. */
  .row-mark {
    --record: var(--tree-thumb);
    --record-solid: 0%;
    display: block;
    flex: none;
    width: calc(var(--record) / 2);
    height: var(--record);
    margin-right: calc(-1 * var(--row-pad, 0px));
    overflow: hidden;
    mask-image: linear-gradient(to right, #000 var(--record-solid), transparent);
  }
  .row-mark.medium {
    --record: 30px;
  }
  .row-mark.held {
    --record-solid: 35%;
  }
</style>
