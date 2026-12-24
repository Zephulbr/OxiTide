import { foldText } from "./searchText";

/// Forgiving a typing mistake: what a query that finds nothing may have meant, from the names in
/// the list itself ("metalica" for Metallica). Only for a query with no match of its own, so what
/// can be found by typing it right never changes. The library's search does the same
/// (`crates/oxitide-local/src/index/closest.rs`); `closestQuery.cases.json` holds both to one
/// answer. Pure: the phone page imports it (`remote/imports.test.ts`).

const WORD = /[\p{L}\p{N}\p{M}]+/gu;
const LETTER = /[\p{L}\p{M}]/u;

/// Mistakes forgiven in a query of so many letters: none in one too short to tell what it meant.
function allowance(letters: number): number {
  return letters < 5 ? 0 : letters < 8 ? 1 : 2;
}

/// Under this, a query only means a whole word that starts as it does; from it on, one with a mistake
/// in it may still be being typed.
const SURE_LETTERS = 6;

interface Guess {
  /// The words meant, as the field writes them.
  text: string;
  distance: number;
  /// Letters of its last word the query has not come to.
  unfinished: number;
}

const better = (a: Guess, b: Guess) => a.distance - b.distance || a.unfinished - b.unfinished;

/// The words of `text` closest to `typed` (folded, without its spaces), when they are close enough.
/// Words are compared run together, so a missing or an extra space is no mistake at all.
function guessIn(typed: string, text: string, limit: number): Guess | null {
  const words = [...text.matchAll(WORD)].map((word) => ({
    start: word.index,
    end: word.index + word[0].length,
    folded: foldText(word[0]),
  }));
  const reach = typed.length + limit;
  let best: Guess | null = null;
  for (let from = 0; from < words.length; from++) {
    let joined = "";
    /// Where each word of `joined` ends.
    const ends: number[] = [];
    for (let at = from; at < words.length && joined.length < reach; at++) {
      joined += words[at].folded;
      ends.push(joined.length);
    }
    // A word of marks alone is no start.
    if (ends[0] === 0 || joined.length + limit < typed.length) continue;
    if (typed.length < SURE_LETTERS && !startsAlike(typed, joined)) continue;
    const distances = distancesToPrefixes(typed, joined.slice(0, reach), limit);
    if (distances === null) continue;
    let word = 0;
    for (let length = 1; length < distances.length; length++) {
      while (length > ends[word]) word += 1;
      const guess = { distance: distances[length], unfinished: ends[word] - length };
      if (guess.distance > limit) continue;
      if (guess.unfinished > 0 && guess.distance > (typed.length < SURE_LETTERS ? 0 : 1)) continue;
      const found = { ...guess, text: text.slice(words[from].start, words[from + word].end) };
      if (best === null || better(found, best) < 0) best = found;
    }
  }
  return best;
}

/// The same first letter, or the first two swapped.
function startsAlike(typed: string, name: string): boolean {
  return typed[0] === name[0] || (typed[0] === name[1] && typed[1] === name[0]);
}

/// The mistakes between `typed` and each prefix of `name`, by the prefix's length: letters wrong,
/// missing, too many, or two neighbours swapped. Null as soon as all of them are past `limit`, which
/// for most names is after a few letters.
function distancesToPrefixes(typed: string, name: string, limit: number): number[] | null {
  let before: number[] = [];
  let last = Array.from({ length: name.length + 1 }, (_, column) => column);
  let lastLeast = 0;
  for (let row = 1; row <= typed.length; row++) {
    const now = [row];
    let least = row;
    for (let column = 1; column <= name.length; column++) {
      const same = typed[row - 1] === name[column - 1];
      let cost = Math.min(last[column] + 1, now[column - 1] + 1, last[column - 1] + (same ? 0 : 1));
      if (row > 1 && column > 1 && typed[row - 1] === name[column - 2] && typed[row - 2] === name[column - 1]) {
        cost = Math.min(cost, before[column - 2] + 1);
      }
      least = Math.min(least, cost);
      now.push(cost);
    }
    // A swap reaches back two rows, so one row past the limit does not decide it.
    if (least > limit && lastLeast > limit) return null;
    lastLeast = least;
    before = last;
    last = now;
  }
  return last;
}

/// What `query` may have meant among `fields` (each row's names: a name on more rows is the likelier
/// one of equals), as the fields write it; null when nothing is close. The answer always finds the
/// rows it came from.
export function closestQuery(query: string, fields: Iterable<string>): string | null {
  const typed = [...query.matchAll(WORD)].map((word) => foldText(word[0])).join("");
  const limit = allowance(typed.length);
  if (limit === 0 || !LETTER.test(typed)) return null;

  const rows = new Map<string, number>();
  for (const field of fields) rows.set(field, (rows.get(field) ?? 0) + 1);
  const guesses = new Map<string, Guess & { rows: number }>();
  for (const [field, count] of rows) {
    const guess = guessIn(typed, field, limit);
    if (guess === null) continue;
    const key = foldText(guess.text);
    const known = guesses.get(key);
    if (known) known.rows += count;
    else guesses.set(key, { ...guess, rows: count });
  }
  let best: { key: string; guess: Guess & { rows: number } } | null = null;
  for (const [key, guess] of guesses) {
    const order =
      best === null
        ? -1
        : better(guess, best.guess) || best.guess.rows - guess.rows || key.length - best.key.length || (key < best.key ? -1 : 1);
    if (order < 0) best = { key, guess };
  }
  return best?.guess.text ?? null;
}

/// A list's filter, forgiving: the rows `run` finds for `query`, or, when it finds none, those for
/// what the query may have meant, and what that was. `fields` is only read then.
export function findOrClosest<T>(
  query: string,
  run: (query: string) => T[],
  fields: () => Iterable<string>,
): { rows: T[]; corrected: string | null } {
  const rows = run(query);
  if (rows.length > 0) return { rows, corrected: null };
  const corrected = closestQuery(query, fields());
  return corrected === null ? { rows, corrected } : { rows: run(corrected), corrected };
}
