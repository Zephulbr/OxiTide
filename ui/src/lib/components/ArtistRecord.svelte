<script lang="ts">
  import { appearance } from "../appearance.svelte";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// One artist in an artists grid (TIDAL's Artists page, Local's Artists page): a round
  /// portrait with the name centred under it. In the Hi-Fi Rack it is a record, the portrait
  /// being the label on a vinyl disc. Without `onclick` the card is not a button (an own
  /// profile with no artist page).
  let {
    picture,
    covers = [],
    name,
    sub,
    onclick,
  }: {
    picture: ArtRef | string | null | undefined;
    /// Four album covers for an artist with no picture: drawn as a 2×2 collage in the
    /// circle instead of one cropped cover (UP plan T6).
    covers?: readonly ArtRef[];
    name: string;
    /// A quiet line under the name ("Your profile").
    sub?: string;
    onclick?: () => void;
  } = $props();
</script>

{#snippet body()}
  <span class="record" aria-hidden="true">
    {#if covers.length === 4}
      <span class="label collage">
        {#each covers as cover, i (i)}<Cover uuid={cover} size={160} radius={0} alt="" />{/each}
      </span>
    {:else}
      <span class="label"><Cover uuid={picture} size={320} radius={160} alt="" /></span>
    {/if}
  </span>
  {#if sub}
    <span class="caption">
      <span class="title">{name}</span>
      <span class="sub">{sub}</span>
    </span>
  {:else}
    <span class="title">{name}</span>
  {/if}
{/snippet}

{#if onclick}
  <button class="card" class:vinyl={appearance.vinylRecords} {onclick}>{@render body()}</button>
{:else}
  <div class="card static" class:vinyl={appearance.vinylRecords}>{@render body()}</div>
{/if}

<style>
  /* The album tile's frame: 10px padding, a 12px gap to the caption. */
  .card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-width: 0;
    padding: 10px;
    border-radius: var(--radius-card);
    text-align: center;
    color: inherit;
  }
  .card:focus-visible {
    outline: none;
  }
  .card:focus-visible .record {
    box-shadow:
      0 0 0 2px var(--bg),
      0 0 0 4px var(--accent),
      0 16px 30px -18px rgba(0, 0, 0, 0.8);
  }
  /* Default: the portrait fills a plain circle, seated by a hairline. */
  .record {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--line), var(--shadow-cover);
  }
  .label {
    position: absolute;
    inset: 0;
    overflow: hidden;
    border-radius: 50%;
    background: var(--surface-3);
  }
  .label :global(.cover) {
    width: 100%;
    height: 100%;
  }
  /* Four covers, two by two, inside the same circle. */
  .collage {
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }
  .collage :global(.cover),
  .collage :global(img) {
    min-width: 0;
    min-height: 0;
    object-fit: cover;
  }
  /* Hover: only the image eases in, inside its circle. */
  .label :global(img) {
    transition: transform var(--dur-view) var(--ease-enter);
  }
  .card:hover .label :global(img) {
    transform: scale(1.06);
  }

  /* Hi-Fi Rack: the disc. Fine grooves, a lead-in ring, a light sheen that
     turns on hover and the portrait as the label around the spindle. */
  .vinyl .record {
    background:
      radial-gradient(circle, transparent 0 66%, rgba(255, 255, 255, 0.05) 66.4% 66.8%, transparent 67.2%),
      repeating-radial-gradient(circle, var(--vinyl) 0 1px, var(--vinyl-groove) 1px 2px);
    box-shadow:
      0 16px 30px -18px rgba(0, 0, 0, 0.8),
      inset 0 0 0 1px rgba(255, 255, 255, 0.05);
  }
  .vinyl .record::before {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: conic-gradient(
      from 20deg,
      transparent 0deg,
      var(--vinyl-sheen) 30deg,
      transparent 64deg,
      transparent 180deg,
      var(--vinyl-sheen) 210deg,
      transparent 244deg
    );
    pointer-events: none;
    transition: transform var(--dur-view) var(--ease-enter);
  }
  .vinyl .label {
    inset: 17%;
    background: linear-gradient(var(--surface-3), var(--surface-3)), var(--vinyl);
    box-shadow:
      0 0 0 3px var(--vinyl),
      0 0 0 4px rgba(255, 255, 255, 0.06);
  }
  /* Spindle hole. */
  .vinyl .record::after {
    content: "";
    position: absolute;
    inset: calc(50% - 4px);
    border-radius: 50%;
    background: var(--vinyl);
    box-shadow:
      inset 0 1px 1px rgba(0, 0, 0, 0.8),
      0 0 0 1px rgba(255, 255, 255, 0.18);
  }
  .vinyl.card:hover .record::before {
    transform: rotate(48deg);
  }
  /* Albums' caption type. The name underlines on hover like every other
     name link (NameLink). */
  .title {
    max-width: 100%;
    font-size: 15px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-underline-offset: 2px;
  }
  .card:hover .title {
    text-decoration: underline;
  }
  /* A name over a quiet line ("Your profile"). */
  .caption {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    max-width: 100%;
    min-width: 0;
  }
  .sub {
    font-size: 12px;
    font-weight: 500;
    color: var(--text-muted);
  }
  /* Not a button: it does not react to hover. */
  .static {
    cursor: default;
  }
  .static:hover .title {
    text-decoration: none;
  }
  .static:hover .label :global(img) {
    transform: none;
  }
  .vinyl.static:hover .record::before {
    transform: none;
  }
</style>
