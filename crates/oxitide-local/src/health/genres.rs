//! Values that list several genres in one (`Pop, Rock, Metal`, `Hard Rock/Heavy Metal`):
//! some taggers and stores write a list, or the path to a genre, as one genre. OxiTide reads
//! such a value as its parts (`every` in the filters and search, `listed` in the mixes), so it
//! is a hint and no problem: only another player sees one genre of that name.
//!
//! Splitting the files is the user's choice, so there is no one-click fix: the hint
//! carries each value's parts and the ones to start with. A comma list is usually a path from
//! the wide to the narrow (`Pop, Rock, Metal`), so its last part starts picked; genres
//! joined by a slash, a bar or a backslash stand side by side, so all of them do.

use std::collections::HashSet;

use super::analyze::tally;
use super::load::File;
use super::{GenrePart, Issue, IssueKind, ValueCount};
use crate::tags::normalize_name;

/// The subject of the one issue: it is about the library's genres as a whole.
const SUBJECT: &str = "genres";

/// The marks that join genres standing side by side.
const JOINS: [char; 3] = ['/', '|', '\\'];

/// Single genres with a mark in their name.
const ONE_GENRE: [&str; 2] = ["singer/songwriter", "singer / songwriter"];

/// The genres a value lists, with whether each starts picked. `None` when the value is one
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

/// The genres a value stands for: the ones it starts with, or itself when it is one genre.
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

/// Adds a genre once; one that is there twice starts picked if either did.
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

/// The one issue for every file with such a value: a row per distinct genre list, the
/// commonest first, with all of its genres as parts, so picking some of them says the file's
/// whole new list. Files with a `meta:` key are left out (the editor refuses them).
pub(super) fn several(files: &[File]) -> Option<Issue> {
    let listed: Vec<&File> = files
        .iter()
        .filter(|file| !file.is_meta() && file.genres.iter().any(|genre| parts(genre).is_some()))
        .collect();
    if listed.is_empty() {
        return None;
    }
    let values = tally(listed.iter().map(|file| (*file, file.genres.clone())))
        .into_iter()
        .map(|tally| {
            let mut all = Vec::new();
            for genre in &tally.key {
                match parts(genre) {
                    Some(list) => list
                        .iter()
                        .for_each(|part| add(&mut all, &part.name, part.keep)),
                    None => add(&mut all, genre, true),
                }
            }
            ValueCount {
                value: Some(tally.key.join("; ")),
                count: u32::try_from(tally.files.len()).unwrap_or(u32::MAX),
                files: tally.files.iter().map(|file| file.track_ref()).collect(),
                parts: all,
            }
        })
        .collect();
    Some(Issue {
        kind: IssueKind::SeveralGenres,
        subject: SUBJECT.to_owned(),
        album: None,
        label: String::new(),
        artist: None,
        art: Vec::new(),
        files: distinct_refs(&listed),
        values,
        fix: None,
    })
}

fn distinct_refs(files: &[&File]) -> Vec<oxitide_core::TrackRef> {
    let mut seen = HashSet::new();
    files
        .iter()
        .filter(|file| seen.insert(file.track.as_str()))
        .map(|file| file.track_ref())
        .collect()
}
