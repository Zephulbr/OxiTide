import { collator, compareText } from "./locale.svelte";
import { formsMatch, searchForms, searchNeedle } from "./searchText";

export type ArtistSort = "date" | "name" | "name-desc";

/// What the artist lists sort and group: TIDAL's favorite artists and Local's artists.
interface Named {
  name: string;
}

/// The section of names in another script (Cyrillic, Greek, Japanese…): the globe.
export const OTHER_SECTION = "other";
const LETTERS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"];
/// Every section of the name index, in A–Z order: "#" (a name that starts with a number
/// or a symbol), the Latin letters, then the other scripts.
export const SECTION_KEYS: readonly string[] = ["#", ...LETTERS, OTHER_SECTION];
const RANK = new Map(SECTION_KEYS.map((key, i) => [key, i]));

/// The name an artist sorts and files under: without a leading "The" ("The Animals"
/// under A). A name that is only "The …" keeps the rest: "The The" files under T.
export function sortName(name: string): string {
  const trimmed = name.trim();
  const rest = /^the\s+(\S.*)$/iu.exec(trimmed);
  return rest ? rest[1] : trimmed;
}

/// The section a name files under. A Latin letter files under its plain letter
/// (Björk under B); one with no plain form under the letter it sorts with (Øystein
/// under O, Łona under L, Ærøskøbing under A). Anything that is not a letter is "#";
/// a letter of another script is `OTHER_SECTION`.
export function sectionOf(name: string): string {
  const first = [...sortName(name)][0];
  if (first === undefined || !/\p{L}/u.test(first)) return "#";
  if (!/\p{Script=Latin}/u.test(first)) return OTHER_SECTION;
  const plain = first.normalize("NFD").replace(/\p{Diacritic}/gu, "").toUpperCase();
  if (plain.length === 1 && plain >= "A" && plain <= "Z") return plain;
  // The last letter that sorts at or before it, by the collator the list sorts with.
  const compare = collator();
  let section = "A";
  for (const letter of LETTERS) {
    if (compare.compare(letter, first) <= 0) section = letter;
  }
  return section;
}

/// Filter artists by name (case, accents and punctuation folded:
/// "ac dc" finds AC/DC; `lib/searchText.ts`), then sort them.
/// "date" keeps the given order (TIDAL's favorites: newest first, as
/// `all_favorite_artists` asks for it, since TIDAL's default is by name).
/// The name orders sort by section first ("#", A–Z, other scripts), then by name
/// without a leading "The", so a section never splits in two, whatever order the
/// language's collation gives the scripts. Returns a new array; the input is never mutated.
export function visibleArtists<T extends Named>(artists: readonly T[], query: string, mode: ArtistSort): T[] {
  const needle = searchNeedle(query);
  const filtered =
    needle === "" ? [...artists] : artists.filter((a) => formsMatch(searchForms(a.name), needle));
  if (mode === "date") return filtered;
  const keyed = filtered.map((artist) => ({
    artist,
    rank: RANK.get(sectionOf(artist.name)) ?? 0,
    sort: sortName(artist.name),
  }));
  keyed.sort((a, b) => a.rank - b.rank || compareText(a.sort, b.sort) || compareText(a.artist.name, b.artist.name));
  if (mode === "name-desc") keyed.reverse();
  return keyed.map((entry) => entry.artist);
}

export interface ArtistGroup<T extends Named = Named> {
  /// The section's key: "#", a letter, or `OTHER_SECTION`.
  letter: string;
  artists: T[];
}

/// Group an already-sorted artist list by section, in the order the sections first
/// appear. A section that comes back later joins its group, so a key never repeats
/// (the index is keyed by it).
export function groupArtists<T extends Named>(artists: readonly T[]): ArtistGroup<T>[] {
  const groups: ArtistGroup<T>[] = [];
  const byLetter = new Map<string, ArtistGroup<T>>();
  for (const artist of artists) {
    const letter = sectionOf(artist.name);
    let group = byLetter.get(letter);
    if (!group) {
      group = { letter, artists: [] };
      byLetter.set(letter, group);
      groups.push(group);
    }
    group.artists.push(artist);
  }
  return groups;
}
