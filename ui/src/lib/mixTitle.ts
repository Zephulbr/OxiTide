import type { LocalMixShelf } from "./api";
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
      // An artist with no mix comes back with an empty name.
      const artist = mix.parts.artist?.name ?? "";
      return artist === "" ? t("local.mix.moreFromArtist") : t("local.mix.title.artist", { artist });
    }
  }
}
