<script lang="ts">
  import { untrack } from "svelte";
  import { coverTint } from "../coverTint";
  import type { ArtRef } from "../refs";
  import Cover from "./Cover.svelte";

  /// A *Similar vibe* mix's cover (V2-D15): its song's cover in front, two of the mix's others
  /// turned away behind it, on the song's own colour (the accent until it is known). Dark in
  /// the light theme too, as a cover is. `covers` has the song's first.
  let { covers }: { covers: readonly ArtRef[] } = $props();

  const song = $derived(covers[0]);
  let found = $state<{ song: ArtRef; color: string } | null>(null);
  const tint = $derived(found?.song === song ? found?.color : undefined);

  $effect(() => {
    const art = song;
    if (!art) return;
    untrack(() => {
      void coverTint(art, "dark", { urgent: false, local: true }).then((color) => {
        if (color) found = { song: art, color };
      });
    });
  });
</script>

<span class="seed" style:--seed-tint={tint}>
  {#if covers[1]}<span class="near left"><Cover uuid={covers[1]} size={160} radius={7} /></span>{/if}
  {#if covers[2]}<span class="near right"><Cover uuid={covers[2]} size={160} radius={7} /></span>{/if}
  <span class="song"><Cover uuid={covers[0] ?? null} size={320} radius={7} /></span>
</span>

<style>
  .seed {
    --seed-tint: var(--accent);
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    background:
      radial-gradient(120% 90% at 50% 100%, color-mix(in oklab, var(--seed-tint) 34%, transparent), transparent 72%),
      linear-gradient(
        160deg,
        color-mix(in oklab, var(--seed-tint) 34%, black),
        color-mix(in oklab, var(--seed-tint) 14%, black)
      );
  }
  .song,
  .near {
    position: absolute;
    top: 50%;
    left: 50%;
    border-radius: 7px;
    box-shadow:
      0 0 0 1px rgb(255 240 225 / 0.1),
      0 6px 16px rgb(0 0 0 / 0.5);
  }
  .song {
    width: 56%;
    transform: translate(-50%, -50%);
  }
  .near {
    width: 42%;
    filter: brightness(0.6) saturate(0.85);
  }
  .left {
    transform: translate(-104%, -50%) rotate(-5deg);
  }
  .right {
    transform: translate(4%, -50%) rotate(5deg);
  }
</style>
