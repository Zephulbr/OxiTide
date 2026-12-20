<script lang="ts">
  import { artistPictureSize, type CoverSize } from "../artwork";
  import { sortName } from "../artistSort";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// An artist's round portrait, filling the box its parent gives it: the picture;
  /// without one, four album covers as a 2×2 collage (UP plan T6) with a gap between
  /// them, so they read as four records rather than one cut-up image; without those,
  /// the name's initial (no music note: it is a person, not a track). The gap and the
  /// initial scale with the box (`cqi`), so one portrait serves the 40px index rows,
  /// the panel and the grid. Decorative: the name is always written beside it.
  let {
    picture,
    covers = [],
    name,
    size = 320,
  }: {
    picture: ArtRef | string | null | undefined;
    covers?: readonly ArtRef[];
    name: string;
    /// About the size it is drawn at. The picture is asked for at the nearest size
    /// every artist picture has (`artistPictureSize`: the 80px rows ask for 160);
    /// a collage's covers ask for half.
    size?: CoverSize;
  } = $props();

  const collage = $derived(covers.length === 4);
  const half = $derived<CoverSize>(size >= 320 ? 160 : 80);
  /// The first letter of the name it files under ("The Animals": A); a name that
  /// starts with no letter shows its first character.
  const initial = $derived([...sortName(name)][0]?.toLocaleUpperCase() ?? "");
</script>

<span class="portrait" aria-hidden="true">
  {#if collage}
    <span class="collage">
      {#each covers as cover, i (i)}<Cover uuid={cover} size={half} radius={0} alt="" />{/each}
    </span>
  {:else if picture}
    <Cover uuid={picture} size={artistPictureSize(size)} radius={9999} alt="" />
  {:else}
    <span class="initial">{initial}</span>
  {/if}
</span>

<style>
  .portrait {
    container-type: inline-size;
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: 50%;
    background: var(--surface-3);
  }
  .portrait :global(.cover) {
    width: 100%;
    height: 100%;
  }
  /* The gap is the room behind the record, so the four covers read as four. */
  .collage {
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
    gap: max(1px, 2.4cqi);
    width: 100%;
    height: 100%;
    background: var(--bg);
  }
  .collage :global(.cover),
  .collage :global(img) {
    min-width: 0;
    min-height: 0;
    object-fit: cover;
  }
  .initial {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    background: linear-gradient(145deg, var(--surface-3), var(--surface-2));
    color: var(--text-muted);
    font-family: var(--font-display);
    font-size: 42cqi;
    font-weight: 800;
    line-height: 1;
    letter-spacing: -0.02em;
    user-select: none;
  }
</style>
