import { nothingLeftToAnalyse } from "./analysisStatus.svelte";
import type { AnalysisStatus, LocalMixShelf, LocalSoundMixes, PageSection, SourceInfo } from "./api";
import { shapeForItemType } from "./media";
import { tidalEnabled } from "./sourceGate";

/// Home is every source's (V2-D11, M6 T45). This file is its composition, as pure
/// functions: which blocks show, in what order, for the sources' states and the
/// shelves that exist. `views/Home.svelte` renders the answer; it decides nothing.

/// Whether Local has shelves to show: it is on and its index can answer. A drive that is
/// away still lists (the same rule as the phone's `localBrowsable`); a source that is off,
/// has no folder yet or failed to open has none.
export type LocalHome = "off" | "on";
/// What Home may ask TIDAL: nothing (switched off), nothing but an invitation (signed
/// out), or everything (`live`).
export type TidalHome = "off" | "signed_out" | "live";

export function localHome(sources: readonly Pick<SourceInfo, "key" | "state">[]): LocalHome {
  const local = sources.find((source) => source.key === "local");
  return local !== undefined && (local.state === "ready" || local.state === "unavailable") ? "on" : "off";
}

/// An empty source list (the read failed) is TIDAL's, as it was before sources existed.
export function tidalHome(sources: readonly Pick<SourceInfo, "key" | "state">[], signedIn: boolean): TidalHome {
  if (!tidalEnabled(sources)) return "off";
  return signedIn ? "live" : "signed_out";
}

/// One block of Home, top to bottom.
export type HomeBlock =
  /// Local is on, its shelves have loaded, and there are none yet.
  | { kind: "local-empty" }
  /// A carousel of mix cards. `fresh` leads Home, `more` follows TIDAL's personal rows.
  | { kind: "local-shelves"; part: LocalShelvesPart; shelves: LocalMixShelf[] }
  /// The sound mixes' own carousel (*Similar vibe* first, then the flow mixes, as sent).
  | { kind: "local-sound"; shelves: LocalMixShelf[] }
  /// No sound mix yet: the library is still being analysed (`analysed` of `needed`).
  | { kind: "local-analysing"; analysed: number; needed: number }
  /// No sound mix, and the library as it is cannot make one: nothing is left to analyse
  /// and `analysed` is under `needed`.
  | { kind: "local-sound-unreachable"; analysed: number; needed: number }
  /// No sound mix yet, and *Analyse library*, which they need, is off.
  | { kind: "local-analysis-off" }
  /// TIDAL's personal rows: Jump back in, Recently played, Made for you, the feed, radios
  /// and the personal rows of TIDAL's own home.
  | { kind: "tidal-personal" }
  /// One compact row inviting a sign-in (TIDAL is on and signed out).
  | { kind: "tidal-invite" }
  /// TIDAL's editorial rows, under the "From TIDAL" heading.
  | { kind: "tidal-editorial" };

export type LocalShelvesPart = "fresh" | "more";

/// The two shelves that lead Home; every other kind follows TIDAL's personal rows.
const FRESH_KINDS: readonly LocalMixShelf["kind"][] = ["recent", "on_repeat"];

export interface HomeInput {
  local: LocalHome;
  tidal: TidalHome;
  /// Local's shelves in the backend's Home order (`local_mixes`).
  shelves: readonly LocalMixShelf[];
  /// The shelves have been read at least once, so "none yet" is true and not just early.
  shelvesLoaded: boolean;
  /// Local's sound mixes (`local_sound_mixes`); `null` until they have been read.
  sound: LocalSoundMixes | null;
  /// *Analyse library* is on; `null` while the setting is not known.
  analysisOn: boolean | null;
  /// The analysis's progress (`local_analysis_status`); `null` until it has been read.
  analysis: AnalysisStatus | null;
}

/// What stands where the sound mixes go: their carousel, a row saying why there is none yet,
/// or nothing. `needed` is the backend's number; a library that has reached it and still has no
/// sound mix gets no row, since neither more analysis nor the setting would be the reason.
/// The row that counts up stands only while the count can still move: with nothing left to
/// analyse it says what the mixes need instead. The status counts what `analysed` counts
/// (this version's analyses) and is the newer of the two reads.
function soundBlock({ sound, analysisOn, analysis }: HomeInput): HomeBlock | null {
  if (sound === null) return null;
  if (sound.shelves.length > 0) return { kind: "local-sound", shelves: sound.shelves };
  if (sound.analysed >= sound.needed || analysisOn === null) return null;
  if (!analysisOn) return { kind: "local-analysis-off" };
  if (analysis !== null && nothingLeftToAnalyse(analysis) && analysis.analysed < sound.needed) {
    return { kind: "local-sound-unreachable", analysed: analysis.analysed, needed: sound.needed };
  }
  return { kind: "local-analysing", analysed: sound.analysed, needed: sound.needed };
}

export function composeHome(input: HomeInput): HomeBlock[] {
  const blocks: HomeBlock[] = [];
  const live = input.tidal === "live";
  if (input.local === "on") {
    const fresh = input.shelves.filter((shelf) => FRESH_KINDS.includes(shelf.kind));
    const more = input.shelves.filter((shelf) => !FRESH_KINDS.includes(shelf.kind));
    const sound = soundBlock(input);
    if (input.shelves.length === 0 && input.shelvesLoaded && sound?.kind !== "local-sound") {
      blocks.push({ kind: "local-empty" });
    }
    if (fresh.length > 0) blocks.push({ kind: "local-shelves", part: "fresh", shelves: fresh });
    if (live) blocks.push({ kind: "tidal-personal" });
    if (more.length > 0) blocks.push({ kind: "local-shelves", part: "more", shelves: more });
    if (sound) blocks.push(sound);
  } else if (live) {
    blocks.push({ kind: "tidal-personal" });
  }
  if (live) blocks.push({ kind: "tidal-editorial" });
  else if (input.tidal === "signed_out") blocks.push({ kind: "tidal-invite" });
  return blocks;
}

/// A row of TIDAL's own home is personal when its module type names a mix **and** most
/// of its items are mixes (`MIX` / `MIX_LIST` item types): TIDAL builds those per account
/// (My Mix, daily and discovery mixes). The two signals must agree. A row with an empty,
/// unknown or disagreeing module type, and every other row, is editorial: the safe side,
/// since editorial rows trail Home under their own heading.
export function isPersonalSection(section: Pick<PageSection, "kind" | "items">): boolean {
  if (!section.kind.toUpperCase().includes("MIX")) return false;
  const items = section.items;
  if (items.length === 0) return false;
  const mixes = items.filter((item) => shapeForItemType(item.item_type) === "mix").length;
  return mixes * 2 > items.length;
}

/// Splits TIDAL's home rows into the personal ones and the editorial rest, in their own
/// order. `taken` holds the ids another personal shelf already shows (the Made-for-you
/// row reads the same mixes from the For You feed): an item in it is dropped, and a row
/// left empty goes with it.
export function splitHomeSections(
  sections: readonly PageSection[],
  taken: ReadonlySet<string> = new Set(),
): { personal: PageSection[]; editorial: PageSection[] } {
  const personal: PageSection[] = [];
  const editorial: PageSection[] = [];
  for (const section of sections) {
    if (!isPersonalSection(section)) {
      editorial.push(section);
      continue;
    }
    const items = section.items.filter((item) => !taken.has(item.id));
    if (items.length > 0) personal.push({ ...section, items });
  }
  return { personal, editorial };
}
