import type { PlaybackState } from "./api";
import { castTier } from "./castTier.svelte";
import { t } from "./i18n.svelte";

/// "<device> · <tier>" while casting (the device alone until the tier is known); null
/// while the PC plays. Reads the player's state, so it is reactive where it is read.
export function castLine(state: Pick<PlaybackState, "cast" | "preferred_quality" | "current">): string | null {
  const info = state.cast;
  if (!info) return null;
  const tier = castTier.label(state);
  return tier === null ? info.device_name : t("cast.line", { device: info.device_name, tier });
}
