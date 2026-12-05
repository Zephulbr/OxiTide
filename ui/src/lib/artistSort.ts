import { compareText } from "./locale.svelte";
import { formsMatch, searchForms, searchNeedle } from "./searchText";

export type ArtistSort = "date" | "name" | "name-desc";

/// What the artist lists sort and group: TIDAL's favorite artists and Local's artists.
interface Named {
  name: string;
}

/// Filter artists by name (case, accents and punctuation folded:
/// "ac dc" finds AC/DC; `lib/searchText.ts`), then sort them.
/// "date" keeps the given order (TIDAL's favorites: newest first, as
/// `all_favorite_artists` asks for it, since TIDAL's default is by name).
/// Returns a new array; the input is never mutated.
export function visibleArtists<T extends Named>(artists: readonly T[], query: string, mode: ArtistSort): T[] {
  const needle = searchNeedle(query);
  const filtered =
    needle === "" ? [...artists] : artists.filter((a) => formsMatch(searchForms(a.name), needle));
  if (mode === "date") return filtered;
  const byName = (a: T, b: T) => compareText(a.name, b.name);
  filtered.sort(mode === "name-desc" ? (a, b) => byName(b, a) : byName);
  return filtered;
}

export interface ArtistGroup<T extends Named = Named> {
  letter: string;
  artists: T[];
}

/// Group an already-sorted artist list into consecutive same-initial runs.
/// Diacritics fold to their base letter (Björk -> B); anything else -> "#".
export function groupArtists<T extends Named>(artists: readonly T[]): ArtistGroup<T>[] {
  const groups: ArtistGroup<T>[] = [];
  for (const artist of artists) {
    const letter = initialOf(artist.name);
    const last = groups[groups.length - 1];
    if (last && last.letter === letter) last.artists.push(artist);
    else groups.push({ letter, artists: [artist] });
  }
  return groups;
}

function initialOf(name: string): string {
  const folded = name
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .trim();
  const first = folded[0]?.toUpperCase() ?? "#";
  return /[A-Z]/.test(first) ? first : "#";
}
