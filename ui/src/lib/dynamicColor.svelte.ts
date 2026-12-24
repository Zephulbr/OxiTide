import type { CoverPalette as ApiPalette } from "./api";
import { accentPalette } from "./accentPalettes";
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
    const seed = appearance.accentSeed;
    if (seed) {
      const look = appearance.accentLook;
      void applier.onSeed(seed, theme, `${look.mode}|${look.tone}|${look.ground ?? ""}`, () => accentPalette(seed, look));
      return;
    }
    void applier.onTrack(cover, appearance.dynamicColor, theme, appearance.material !== null || appearance.deskTone !== null);
  });
}
