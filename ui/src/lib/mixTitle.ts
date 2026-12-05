import type { LocalMixShelf, LocalSoundMixBand } from "./api";
import { t } from "./i18n.svelte";

/// A mix's title as the UI words it (V2-D15). The backend sends data, not a sentence:
/// the kind picks a whole message and the parts fill its placeholders. Keys are
/// written out in full, so `check.mjs` can see them.
export function mixTitle(mix: Pick<LocalMixShelf, "kind" | "parts">): string {
  switch (mix.kind) {
    case "recent":
      return t("local.mix.title.recent");
    case "on_repeat":
      return t("local.mix.title.onRepeat");
    case "rediscover":
      return t("local.mix.title.rediscover");
    case "never_played":
      return t("local.mix.title.neverPlayed");
    case "genre":
      return t("local.mix.title.genre", { genre: mix.parts.genre ?? "" });
    case "decade":
      // A string: a number would be formatted with a group separator ("1,990").
      return t("local.mix.title.decade", { decade: String(mix.parts.decade ?? "") });
    case "artist": {
      // TIDAL's words for its artist mix, so the two read the same. An artist with no mix
      // comes back with an empty name.
      const name = mix.parts.artist?.name ?? "";
      return name === "" ? t("artist.mix") : t("artist.mixNamed", { name });
    }
    case "similar": {
      // The seed's title is empty when its row could not be read.
      const title = mix.parts.track?.title ?? "";
      return title === "" ? t("local.mix.title.similarVibe") : t("local.mix.title.similarTo", { title });
    }
    case "flow":
      return flowTitle(mix.parts.band ?? "steady");
  }
}

function flowTitle(band: LocalSoundMixBand): string {
  switch (band) {
    case "calm":
      return t("local.mix.title.flowCalm");
    case "steady":
      return t("local.mix.title.flowSteady");
    case "lively":
      return t("local.mix.title.flowLively");
  }
}
