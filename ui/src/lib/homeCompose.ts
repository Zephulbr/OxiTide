import type { LocalMixShelf, LocalSoundMixes, PageSection, SourceInfo } from "./api";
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
  /// The one carousel of Local's mixes, picked from all of them; its link opens the page with
  /// the rest (`views/LocalMixes.svelte`).
  | { kind: "local-mixes"; shelves: LocalMixShelf[] }
  /// TIDAL's personal rows: Jump back in, Recently played, Made for you, the feed, radios
  /// and the personal rows of TIDAL's own home.
  | { kind: "tidal-personal" }
  /// One compact row inviting a sign-in (TIDAL is on and signed out).
  | { kind: "tidal-invite" }
  /// TIDAL's editorial rows, under the "From TIDAL" heading.
  | { kind: "tidal-editorial" };

export interface HomeInput {
  local: LocalHome;
  tidal: TidalHome;
  /// Local's shelves in the backend's order (`local_mixes`).
  shelves: readonly LocalMixShelf[];
  /// The shelves have been read at least once, so "none yet" is true and not just early.
  shelvesLoaded: boolean;
  /// Local's sound mixes (`local_sound_mixes`); `null` until they have been read.
  sound: LocalSoundMixes | null;
}

/// The kinds Home's row takes, in its order, and how many of each: what the listener plays
/// first, then what fits it by sound, then a few ways into the rest of the library.
const HOME_ROW: readonly [LocalMixShelf["kind"], number][] = [
  ["on_repeat", 1],
  ["recent", 1],
  ["similar", 2],
  ["rediscover", 1],
  ["never_played", 1],
  ["flow", 3],
  ["genre", 2],
  ["decade", 2],
];

/// Home's row of Local's mixes. The Mixes page has them all.
export function homeMixes(shelves: readonly LocalMixShelf[], sound: LocalSoundMixes | null): LocalMixShelf[] {
  const all = [...shelves, ...(sound?.shelves ?? [])];
  return HOME_ROW.flatMap(([kind, most]) => all.filter((shelf) => shelf.kind === kind).slice(0, most));
}

export function composeHome(input: HomeInput): HomeBlock[] {
  const blocks: HomeBlock[] = [];
  if (input.local === "on") {
    const mixes = homeMixes(input.shelves, input.sound);
    if (mixes.length > 0) blocks.push({ kind: "local-mixes", shelves: mixes });
    else if (input.shelvesLoaded) blocks.push({ kind: "local-empty" });
  }
  if (input.tidal === "live") blocks.push({ kind: "tidal-personal" }, { kind: "tidal-editorial" });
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
