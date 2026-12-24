//! What a search that finds nothing may have meant: the name in the library closest to it
//! ("metalica" for Metallica).
//!
//! The UI's list filters do the same (`ui/src/lib/closestQuery.ts`), and
//! `ui/src/lib/closestQuery.cases.json` holds both to one answer: change them together.

use std::cmp::Reverse;
use std::collections::HashMap;

use unicode_normalization::char::{canonical_combining_class, is_combining_mark};
use unicode_normalization::UnicodeNormalization;

/// Under this many letters a query only means a whole word that starts as it does; from it on,
/// one with a mistake in it may still be being typed.
const SURE_LETTERS: usize = 6;

/// Mistakes forgiven in a query of so many letters: none in one too short to tell what it
/// meant.
fn allowance(letters: usize) -> usize {
    match letters {
        0..5 => 0,
        5..8 => 1,
        _ => 2,
    }
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || is_combining_mark(character)
}

/// A word without case and accents.
fn folded(word: &str) -> impl Iterator<Item = char> + '_ {
    word.nfd()
        .filter(|character| canonical_combining_class(*character) == 0)
        .flat_map(char::to_lowercase)
}

/// The words of `text` with where each starts and ends in it.
fn words(text: &str) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices() {
        match (is_word(character), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                words.push((from, at));
                start = None;
            }
            _ => {}
        }
    }
    words.extend(start.map(|from| (from, text.len())));
    words
}

/// Some neighbouring words of a name, as it writes them.
struct Guess<'a> {
    text: &'a str,
    distance: usize,
    /// Letters of its last word the query has not come to.
    unfinished: usize,
}

impl Guess<'_> {
    fn rank(&self) -> (usize, usize) {
        (self.distance, self.unfinished)
    }
}

/// The mistakes between `typed` and each prefix of `name`, by the prefix's length: letters
/// wrong, missing, too many, or two neighbours swapped. `None` as soon as all of them are past
/// `limit`, which for most names is after a few letters.
fn distances_to_prefixes(typed: &[char], name: &[char], limit: usize) -> Option<Vec<usize>> {
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=name.len()).collect();
    let mut last_least = 0;
    for row in 1..=typed.len() {
        let mut now = Vec::with_capacity(name.len() + 1);
        now.push(row);
        let mut least = row;
        for column in 1..=name.len() {
            let wrong = usize::from(typed[row - 1] != name[column - 1]);
            let mut cost = (last[column] + 1)
                .min(now[column - 1] + 1)
                .min(last[column - 1] + wrong);
            if row > 1
                && column > 1
                && typed[row - 1] == name[column - 2]
                && typed[row - 2] == name[column - 1]
            {
                cost = cost.min(before[column - 2] + 1);
            }
            least = least.min(cost);
            now.push(cost);
        }
        // A swap reaches back two rows, so one row past the limit does not decide it.
        if least > limit && last_least > limit {
            return None;
        }
        last_least = least;
        before = last;
        last = now;
    }
    Some(last)
}

/// The same first letter, or the first two swapped.
fn starts_alike(typed: &[char], name: &[char]) -> bool {
    typed.first() == name.first()
        || (name.len() > 1 && typed.first() == name.get(1) && typed.get(1) == name.first())
}

/// The words of `text` closest to `typed`, when they are close enough. Words are compared run
/// together, so a missing or an extra space is no mistake at all.
fn guess_in<'a>(typed: &[char], text: &'a str, limit: usize) -> Option<Guess<'a>> {
    let words = words(text);
    let reach = typed.len() + limit;
    let sure = typed.len() >= SURE_LETTERS;
    let mut best: Option<Guess<'a>> = None;
    for from in 0..words.len() {
        let mut joined: Vec<char> = Vec::with_capacity(reach);
        // Where each word of `joined` ends.
        let mut ends = Vec::new();
        for &(start, end) in &words[from..] {
            if joined.len() >= reach {
                break;
            }
            joined.extend(folded(&text[start..end]));
            ends.push(joined.len());
        }
        // A word of marks alone is no start.
        if ends[0] == 0 || joined.len() + limit < typed.len() {
            continue;
        }
        if !sure && !starts_alike(typed, &joined) {
            continue;
        }
        let name = &joined[..joined.len().min(reach)];
        let Some(distances) = distances_to_prefixes(typed, name, limit) else {
            continue;
        };
        let mut word = 0;
        for (length, &distance) in distances.iter().enumerate().skip(1) {
            while length > ends[word] {
                word += 1;
            }
            let unfinished = ends[word] - length;
            if distance > limit || (unfinished > 0 && distance > usize::from(sure)) {
                continue;
            }
            let guess = Guess {
                text: &text[words[from].0..words[from + word].1],
                distance,
                unfinished,
            };
            if best.as_ref().is_none_or(|best| guess.rank() < best.rank()) {
                best = Some(guess);
            }
        }
    }
    best
}

/// What `query` may have meant among `names`, each with how many rows have it (the likelier one
/// of equals has more), as the name writes it; `None` when nothing is close.
pub(super) fn closest<'a>(
    query: &str,
    names: impl IntoIterator<Item = (&'a str, u32)>,
) -> Option<&'a str> {
    let typed: Vec<char> = words(query)
        .into_iter()
        .flat_map(|(start, end)| folded(&query[start..end]))
        .collect();
    let limit = allowance(typed.len());
    if limit == 0 || typed.iter().all(|character| character.is_numeric()) {
        return None;
    }
    let mut guesses: HashMap<String, (Guess<'a>, u32)> = HashMap::new();
    for (name, rows) in names {
        if let Some(guess) = guess_in(&typed, name, limit) {
            guesses
                .entry(folded(guess.text).collect())
                .and_modify(|(_, known)| *known = known.saturating_add(rows))
                .or_insert((guess, rows));
        }
    }
    guesses
        .into_iter()
        .min_by_key(|(key, (guess, rows))| {
            (
                guess.rank(),
                Reverse(*rows),
                key.chars().count(),
                key.clone(),
            )
        })
        .map(|(_, (guess, _))| guess.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UI's cases (`closestQuery.test.ts` runs them too).
    const CASES: &str = include_str!("../../../../ui/src/lib/closestQuery.cases.json");

    #[test]
    fn a_mistyped_query_means_what_the_uis_filters_say_it_means() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(CASES).unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let query = case["query"].as_str().unwrap();
            let mut names: Vec<(&str, u32)> = Vec::new();
            for field in case["fields"].as_array().unwrap() {
                let field = field.as_str().unwrap();
                match names.iter_mut().find(|(name, _)| *name == field) {
                    Some((_, rows)) => *rows += 1,
                    None => names.push((field, 1)),
                }
            }
            assert_eq!(
                closest(query, names),
                case["closest"].as_str(),
                "{}: {query}",
                case["about"]
            );
        }
    }

    #[test]
    fn a_very_long_query_means_nothing() {
        assert_eq!(closest(&"metallica ".repeat(400), [("Metallica", 1)]), None);
    }
}
