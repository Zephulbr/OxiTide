import { SvelteMap } from "svelte/reactivity";
import { applyToDocument, createPaletteApplier } from "../lib/coverPalette";
import type { ArtRef } from "../lib/refs";
import type { RemoteApi } from "./api";
import type { RemoteStore } from "./store.svelte";
import { theme } from "./theme.svelte";

/// How bright a cover is at its brightest (`ceiling_l`), for the covers seen so far. The phone cannot read a TIDAL
/// cover's own pixels: they come from another origin.
export const coverCeilings = new SvelteMap<ArtRef, number>();

/// Atmosphere dynamic colour on the phone: the PC analyses the current cover
/// (cached there) and the page applies the same `--dyn-*` tokens the desktop
/// does; components keep reading semantic tokens. Call from a component.
export function startDynamicColor(api: RemoteApi, store: RemoteStore) {
  const applier = createPaletteApplier(applyToDocument, async (art, room) => {
    const palette = await api.analyzeCover(art, room);
    coverCeilings.set(art, palette.ceiling_l);
    return palette;
  });
  const cover = $derived(store.state?.current?.cover ?? null);
  $effect(() => {
    void applier.onTrack(cover, "full", theme.current);
  });
}
