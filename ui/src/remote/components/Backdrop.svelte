<script lang="ts">
  import type { ArtRef } from "../../lib/refs";
  import { useFrame } from "../context";
  import { art } from "../convert";
  import { coverTones } from "../dynamic.svelte";
  import { soften, softens } from "../room";
  import { theme } from "../theme.svelte";
  import { lightFor } from "../tones";
  import { Turns } from "../turns.svelte";

  /// The Atmosphere room behind every page: the current cover, heavily
  /// blurred and slowly drifting, under the shared scrim. Two layers
  /// crossfade on track change; the next image is preloaded first.
  /// The blur is drawn once per cover (`room.ts`), not while it moves.
  let {
    cover,
    /// Another one covers it: it stands still, and is not drawn.
    hidden = false,
  }: { cover: ArtRef | null; hidden?: boolean } = $props();
  const { shell } = useFrame();

  let canvases = $state<[HTMLCanvasElement | null, HTMLCanvasElement | null]>([null, null]);
  type Drawn = { picture: HTMLImageElement; cover: ArtRef | null };
  const drawn: [Drawn | null, Drawn | null] = [null, null];
  /// Text stands on it: a pale cover is held down in the dark, once the PC has said how pale it is.
  const lit = (of: ArtRef | null) => lightFor(of ? coverTones.get(of) : undefined, theme.current);

  function draw(layer: 0 | 1) {
    const [canvas, now] = [canvases[layer], drawn[layer]];
    if (!canvas || !now) return;
    const saturate = Number(getComputedStyle(canvas).getPropertyValue("--backdrop-saturate")) || 1;
    soften(canvas, now.picture, saturate + 0.05, lit(now.cover));
  }

  const pictures = new Turns(
    () => art(cover, 320),
    (picture, layer) => {
      drawn[layer] = { picture, cover };
      if (softens) draw(layer);
    },
  );

  /// While something scrolls, or the player or the tabs move, it stands still: nobody sees it drift then, and the
  /// frames are needed elsewhere.
  const REST_MS = 250;
  function rests(node: HTMLElement) {
    let resting: ReturnType<typeof setTimeout> | null = null;
    const rest = () => {
      if (resting) clearTimeout(resting);
      else node.classList.add("still");
      resting = setTimeout(() => {
        resting = null;
        node.classList.remove("still");
      }, REST_MS);
    };
    // A box's own scrolling does not bubble.
    document.addEventListener("scroll", rest, { capture: true, passive: true });
    let moves = false;
    const stop = shell.watch(() => moves && rest());
    moves = true;
    return {
      destroy() {
        stop();
        if (resting) clearTimeout(resting);
        document.removeEventListener("scroll", rest, { capture: true });
      },
    };
  }

  // A light room is more colourful.
  $effect(() => {
    void [theme.current, lit(cover)];
    draw(0);
    draw(1);
  });
</script>

<div class="backdrop" class:hidden aria-hidden="true" style:--light={lit(cover)} use:rests>
  {#each [0, 1] as i (i)}
    {#if softens}
      <canvas class="cover" class:active={pictures.active === i && pictures.layers[i] !== ""} bind:this={canvases[i]}></canvas>
    {:else if pictures.layers[i]}
      <img class="cover" class:active={pictures.active === i} src={pictures.layers[i]} alt="" draggable="false" />
    {/if}
  {/each}
  <div class="glow"></div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 0;
    overflow: hidden;
    pointer-events: none;
    background: linear-gradient(160deg, var(--room-top), var(--bg));
  }
  .hidden {
    visibility: hidden;
  }
  .hidden .cover,
  .backdrop:global(.still) .cover {
    animation-play-state: paused;
  }
  .cover {
    position: absolute;
    inset: -10%;
    width: 120%;
    height: 120%;
    object-fit: cover;
    opacity: 0;
    transform: scale(1.15);
    transition: opacity var(--dur-mood) linear;
    animation: drift 38s var(--ease-in-out) infinite alternate;
  }
  img {
    filter: blur(56px) saturate(calc(var(--backdrop-saturate) + 0.05)) brightness(var(--light));
  }
  .active {
    opacity: 1;
  }
  /* A soft wash of the cover's accent at the top, then the shared scrim
     (structural floor: never below the Atmosphere scrim). */
  .glow {
    position: absolute;
    inset: 0;
    background:
      radial-gradient(90% 55% at 50% 0%, var(--remote-wash), transparent 70%),
      linear-gradient(180deg, var(--scrim-top), var(--scrim-bottom));
  }
  @keyframes drift {
    from {
      transform: scale(1.15) translate3d(-3%, -2%, 0) rotate(-2deg);
    }
    to {
      transform: scale(1.25) translate3d(3%, 2%, 0) rotate(2deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .cover {
      animation: none;
    }
  }
  /* A contrast theme has plain ground: no picture under the words. */
  @media (forced-colors: active) {
    .backdrop {
      background: Canvas;
    }
    .backdrop > * {
      display: none;
    }
  }
</style>
