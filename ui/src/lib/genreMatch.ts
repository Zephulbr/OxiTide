import type { GenreHit } from "./api";
import { searchNeedle } from "./searchText";

/// The genres with every word typed in their name, the last one as far as it is typed, as the
/// library's own search matches them (`index/genres.rs`): the genre of that very name first,
/// then the largest by `count`. Nothing typed matches nothing.
export function matchGenres(
  genres: readonly GenreHit[],
  query: string,
  count: (genre: GenreHit) => number = (genre) => genre.tracks,
): GenreHit[] {
  const needle = searchNeedle(query);
  if (needle === "") return [];
  const words = needle.split(" ");
  const last = words.pop() as string;
  return genres
    .map((genre) => ({ genre, name: searchNeedle(genre.name) }))
    .filter(({ name }) => {
      const own = name.split(" ");
      return words.every((word) => own.includes(word)) && own.some((word) => word.startsWith(last));
    })
    .sort((a, b) => Number(b.name === needle) - Number(a.name === needle) || count(b.genre) - count(a.genre))
    .map(({ genre }) => genre);
}

/// What is left of a genre's name after the text that starts it, in any case: "al" for "MET" in
/// "Metal". Empty when the name starts otherwise ("met" in "Heavy Metal").
export function genreEnding(name: string, typed: string): string {
  return typed !== "" && name.slice(0, typed.length).toLowerCase() === typed.toLowerCase() ? name.slice(typed.length) : "";
}
