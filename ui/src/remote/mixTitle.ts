import type { LocalMixShelf } from "../lib/api";
import { t } from "./i18n.svelte";

/// A Local mix's title in the phone's words (V2-D15). The PC sends the kind and its parts,
/// never a sentence; this is the desktop's `lib/mixTitle.ts` over the phone's own
/// catalog, which cannot import the desktop's (`imports.test.ts`).
export function mixTitle(mix: Pick<LocalMixShelf, "kind" | "parts">): string {
  switch (mix.kind) {
    case "recent":
      return t("mix.title.recent");
    case "on_repeat":
      return t("mix.title.onRepeat");
    case "rediscover":
      return t("mix.title.rediscover");
    case "never_played":
      return t("mix.title.neverPlayed");
    case "genre":
      return t("mix.title.genre", { genre: mix.parts.genre ?? "" });
    case "decade":
      // A string: a number would be formatted with a group separator ("1,990").
      return t("mix.title.decade", { decade: String(mix.parts.decade ?? "") });
    case "artist":
      return t("mix.title.artist", { artist: mix.parts.artist?.name ?? "" });
  }
}
