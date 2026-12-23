import { api, type CoverPalette } from "./api";
import type { ArtRef } from "./refs";

/// The playing cover's palette, asked for once however many need it: the accent
/// (dynamicColor.svelte.ts) and Glass's tint (tintLayer.svelte.ts) both do, at the same moment.
let last: { key: string; palette: Promise<CoverPalette> } | null = null;

/// `glass`: the accent is fitted to an ordinary desktop behind the window, not to the cover
/// (plan P-5).
export function coverPalette(cover: ArtRef, theme: "dark" | "light", glass = false): Promise<CoverPalette> {
  const key = `${glass ? "glass" : "cover"}|${theme}|${cover}`;
  if (last?.key === key) return last.palette;
  const palette = api.analyzeCover(cover, theme, glass ? "desktop" : "cover");
  const entry = { key, palette };
  last = entry;
  // A failure is not kept: the next track, or the next one to ask, tries again.
  palette.catch(() => {
    if (last === entry) last = null;
  });
  return palette;
}
