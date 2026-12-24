import { api, type AccentLook, type CoverPalette } from "./api";

/// The accent roles of a chosen colour (custom, or the desktop's), fitted to a look. The page and
/// Settings' pictures ask for the same few, so the answers are kept.
const kept = new Map<string, Promise<CoverPalette>>();
const MOST = 32;

export function accentPalette(color: string, look: AccentLook): Promise<CoverPalette> {
  const key = `${color}|${look.theme}|${look.mode}|${look.tone}|${look.ground ?? ""}`;
  const known = kept.get(key);
  if (known) return known;
  const palette = api.accentPalette(color, look);
  const oldest = kept.keys().next();
  if (kept.size >= MOST && !oldest.done) kept.delete(oldest.value);
  kept.set(key, palette);
  // A failure is not kept: the next one to ask tries again.
  palette.catch(() => kept.delete(key));
  return palette;
}
