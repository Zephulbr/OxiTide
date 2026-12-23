//! Values that list several genres in one (`Pop, Rock, Metal`, `Hard Rock/Heavy Metal`):
//! some taggers and stores write a list, or the path to a genre, as one genre. OxiTide reads
//! such a value as its parts, so it is nothing to fix: all of them in the filters and search
//! (`every`), the ones to go by in the mixes (`listed`). A comma list is usually a path from
//! the wide to the narrow (`Pop, Rock, Metal`), so the mixes go by its last part; genres joined
//! by a slash, a bar or a backslash stand side by side, so they go by all of them.

use crate::tags::normalize_name;

/// One genre of a value that lists several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GenrePart {
    pub name: String,
    /// The mixes go by it.
    pub keep: bool,
}

/// The marks that join genres standing side by side.
const JOINS: [char; 3] = ['/', '|', '\\'];

/// Single genres with a mark in their name.
const ONE_GENRE: [&str; 2] = ["singer/songwriter", "singer / songwriter"];

/// The genres a value lists, with whether the mixes go by each. `None` when the value is one
/// genre.
pub(super) fn parts(value: &str) -> Option<Vec<GenrePart>> {
    if ONE_GENRE.contains(&normalize_name(value).as_str()) {
        return None;
    }
    let pieces = split_commas(value)?;
    let last = pieces.len().saturating_sub(1);
    let mut out: Vec<GenrePart> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        for name in split_joined(piece) {
            add(&mut out, name, index == last);
        }
    }
    (out.len() > 1).then_some(out)
}

/// The genres the mixes go by, or the value itself when it is one genre.
pub fn listed(value: &str) -> Vec<String> {
    match parts(value) {
        Some(parts) => parts
            .into_iter()
            .filter(|part| part.keep)
            .map(|part| part.name)
            .collect(),
        None => vec![value.to_owned()],
    }
}

/// Every genre a value lists, or itself when it is one genre: what the album and track
/// filters and search go by (`index::genres`).
pub fn every(value: &str) -> Vec<String> {
    match parts(value) {
        Some(parts) => parts.into_iter().map(|part| part.name).collect(),
        None => vec![value.to_owned()],
    }
}

/// The parts between commas, trimmed. `None` for a list in prose (`Folk, World, & Country`),
/// which is one genre's name. A comma inside a number is no separator.
fn split_commas(value: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, _) in value.match_indices(',') {
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if digit(value[..at].chars().next_back()) && digit(value[at + 1..].chars().next()) {
            continue;
        }
        out.push(value[start..at].trim());
        start = at + 1;
    }
    out.push(value[start..].trim());
    let prose = |part: &&str| {
        let lower = part.to_lowercase();
        part.starts_with('&') || lower.starts_with("and ")
    };
    if out.iter().skip(1).any(prose) {
        return None;
    }
    out.retain(|part| !part.is_empty());
    Some(out)
}

/// The genres a piece joins with a slash, a bar or a backslash; the piece itself when one
/// side is too short to be a genre (`N/A`).
fn split_joined(piece: &str) -> Vec<&str> {
    let names: Vec<&str> = piece
        .split(JOINS)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    let short = |name: &&str| name.chars().filter(|c| c.is_alphanumeric()).count() < 2;
    if names.iter().any(short) {
        return vec![piece];
    }
    names
}

/// Adds a genre once; one that is there twice is kept if either is.
fn add(parts: &mut Vec<GenrePart>, name: &str, keep: bool) {
    let key = normalize_name(name);
    match parts
        .iter_mut()
        .find(|part| normalize_name(&part.name) == key)
    {
        Some(part) => part.keep |= keep,
        None => parts.push(GenrePart {
            name: name.to_owned(),
            keep,
        }),
    }
}
