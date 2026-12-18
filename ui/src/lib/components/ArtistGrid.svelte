<script lang="ts">
  import type { Snippet } from "svelte";

  /// The Artists pages in Date added order (TIDAL's and Local's): the round portraits
  /// (`ArtistRecord`) in one plain grid, with no letters, since dates have none. Albums'
  /// columns: eight across a wide window, stepping down as the page narrows (the page
  /// is the size container; a query, not a JS count: the queue dock's glide measures
  /// layout synchronously, AGENTS.md).
  let { arrive = false, children }: { arrive?: boolean; children: Snippet } = $props();
</script>

<div class="artist-grid pane" class:arrive>{@render children()}</div>

<style>
  .artist-grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 8), minmax(0, 1fr));
    gap: 18px 14px;
    padding-top: 18px;
  }
  @container (max-width: 1240px) {
    .artist-grid { --cols: 7; }
  }
  @container (max-width: 1080px) {
    .artist-grid { --cols: 6; }
  }
  @container (max-width: 920px) {
    .artist-grid { --cols: 5; }
  }
  @container (max-width: 760px) {
    .artist-grid { --cols: 4; }
  }
  @container (max-width: 600px) {
    .artist-grid { --cols: 3; }
  }
  @container (max-width: 440px) {
    .artist-grid { --cols: 2; }
  }
</style>
