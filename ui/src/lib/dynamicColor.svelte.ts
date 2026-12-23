import type { CoverPalette as ApiPalette } from "./api";
import { appearance } from "./appearance.svelte";
import { applyToDocument, createPaletteApplier } from "./coverPalette";
import { coverPalette } from "./coverPalettes";
import { whenSettled } from "./expand";
import type { Player } from "./player.svelte";

export type CoverPalette = ApiPalette;
export { paletteTokens, createPaletteApplier, type DynamicColorApply } from "./coverPalette";

export function createDynamicColor(player: Player) {
  // Writing the colours restyles the whole page, so a mode change's moving rows go first.
  const applier = createPaletteApplier((tokens) => whenSettled(() => applyToDocument(tokens)), coverPalette);
  const cover = $derived(player.state.current?.cover ?? null);
  const theme = $derived(appearance.resolvedTheme);
  $effect(() => {
    void applier.onTrack(cover, appearance.dynamicColor, theme, appearance.material !== null);
  });
}
