import type { LocalMixShelf, LocalSoundMixBand } from "../lib/api";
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
    case "similar": {
      // The seed's title is empty when its row could not be read.
      const title = mix.parts.track?.title ?? "";
      return title === "" ? t("mix.title.similarVibe") : t("mix.title.similarTo", { title });
    }
    case "flow":
      return flowTitle(mix.parts.band ?? "steady");
  }
}

function flowTitle(band: LocalSoundMixBand): string {
  switch (band) {
    case "calm":
      return t("mix.title.flowCalm");
    case "steady":
      return t("mix.title.flowSteady");
    case "lively":
      return t("mix.title.flowLively");
  }
}
