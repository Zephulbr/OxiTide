//! Names that differ only by case, surrounding spaces or trailing punctuation
//! (`Beatles` / `beatles ` / `Beatles.`), across the library.
//!
//! A name's *loose key* is its normalised form (`tags::normalize_name`: NFC, lowercase,
//! collapsed spaces) without trailing punctuation. `AC/DC` and `ACDC` stay apart: only
//! the end of a name is looked at. A name that is nothing but punctuation keeps it
//! (`!!!` is a name).
//!
//! The same loose key with two or more different spellings is one issue, with the
//! spellings and their files. Two files that spell a name the same way are not an issue,
//! whatever else they have in common.

use std::collections::HashMap;

use super::analyze::{build_fix, hashed, leader, tally, values, Tally};
use super::load::File;
use super::split::Folders;
use super::{FixChange, FixKind, Issue, IssueKind, Set};
use crate::tags::normalize_name;

/// The loose key of a name; see the module doc.
pub(super) fn loose(name: &str) -> String {
    let normal = normalize_name(name);
    let trimmed = normal.trim_end_matches(|c: char| {
        c.is_whitespace()
            || c.is_ascii_punctuation()
            || matches!(
                c,
                '\u{2026}'
                    | '\u{2018}'
                    | '\u{2019}'
                    | '\u{201c}'
                    | '\u{201d}'
                    | '\u{3001}'
                    | '\u{3002}'
            )
    });
    if trimmed.is_empty() {
        normal
    } else {
        trimmed.to_owned()
    }
}

/// The three library-wide checks. `files` is in album order.
pub(super) fn near_duplicates(files: &[File], folders: &Folders) -> Vec<Issue> {
    let mut issues = Vec::new();
    album_artists(files, &mut issues);
    album_titles(files, folders, &mut issues);
    artists(files, &mut issues);
    issues
}

/// Groups `items` by loose key, in the order the keys are first met.
fn by_loose<T>(items: impl Iterator<Item = (String, T)>) -> Vec<(String, Vec<T>)> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<(String, Vec<T>)> = Vec::new();
    for (key, item) in items {
        match at.get(&key) {
            Some(&index) => out[index].1.push(item),
            None => {
                at.insert(key.clone(), out.len());
                out.push((key, vec![item]));
            }
        }
    }
    out
}

/// Album artists: the files' album-artist tags, spelling against spelling. The fix
/// writes the commonest spelling to the others.
fn album_artists(files: &[File], issues: &mut Vec<Issue>) {
    let groups = by_loose(files.iter().filter_map(|file| {
        file.album_artist_text()
            .map(|name| (loose(name), (file, name.to_owned())))
    }));
    for (key, members) in groups {
        let tallies = tally(members.iter().map(|(file, name)| (*file, name.clone())));
        if tallies.len() < 2 {
            continue;
        }
        let fix = most_common_spelling(&tallies, |name| FixChange {
            album_artist: Some(Set::Set(name)),
            ..FixChange::default()
        });
        let label = tallies[0].key.trim().to_owned();
        let ordered = distinct(members.iter().map(|(file, _)| *file));
        issues.push(group_issue(
            IssueKind::NearDuplicateAlbumArtist,
            key,
            label,
            ordered,
            &tallies,
            fix,
        ));
    }
}

/// Album titles, among the files of one album artist (or, with none, of one folder, and in
/// a folder of several albums of one track artist too): two artists who both made a
/// "Greatest Hits" are not near-duplicates. The fix writes the commonest spelling to the
/// others.
fn album_titles(files: &[File], folders: &Folders, issues: &mut Vec<Issue>) {
    let groups = by_loose(files.iter().filter_map(|file| {
        let title = file.album_title_text()?;
        let scope = match file.album_artist_text() {
            Some(artist) => format!("aa:{}", loose(artist)),
            None => {
                let folder = file.folder_key();
                let artist = if folders.is_one_album(&folder) {
                    None
                } else {
                    file.first_artist()
                };
                hashed("dir", &[&folder, artist.as_deref().unwrap_or_default()])
            }
        };
        Some((
            format!("{scope}\u{1f}{}", loose(title)),
            (file, title.to_owned()),
        ))
    }));
    for (key, members) in groups {
        let tallies = tally(members.iter().map(|(file, title)| (*file, title.clone())));
        if tallies.len() < 2 {
            continue;
        }
        let fix = most_common_spelling(&tallies, |title| FixChange {
            album: Some(Set::Set(title)),
            ..FixChange::default()
        });
        let label = tallies[0].key.trim().to_owned();
        let ordered = distinct(members.iter().map(|(file, _)| *file));
        issues.push(group_issue(
            IssueKind::NearDuplicateAlbumTitle,
            key,
            label,
            ordered,
            &tallies,
            fix,
        ));
    }
}

/// Track artists, by the names the files credit them under. A name is a list value
/// (`artists`) and a file may credit several, so these get *Fix…* in the editor, never a
/// one-click fix.
fn artists(files: &[File], issues: &mut Vec<Issue>) {
    let groups = by_loose(files.iter().flat_map(|file| {
        file.credits
            .iter()
            .map(move |credit| (loose(&credit.name), (file, credit.name.clone())))
    }));
    for (key, members) in groups {
        let tallies = tally(members.iter().map(|(file, name)| (*file, name.clone())));
        if tallies.len() < 2 {
            continue;
        }
        let label = tallies[0].key.trim().to_owned();
        let ordered = distinct(members.iter().map(|(file, _)| *file));
        issues.push(group_issue(
            IssueKind::NearDuplicateArtist,
            key,
            label,
            ordered,
            &tallies,
            None,
        ));
    }
}

/// One issue for a group: `ordered` are its files in album order, each once.
fn group_issue(
    kind: IssueKind,
    subject: String,
    label: String,
    ordered: Vec<&File>,
    tallies: &[Tally<'_, String>],
    fix: Option<super::Fix>,
) -> Issue {
    Issue {
        kind,
        subject,
        album: None,
        label,
        files: ordered.iter().map(|file| file.track_ref()).collect(),
        values: values(tallies, |tally| Some(tally.key.clone())),
        fix,
    }
}

/// The files of `members`, each once, in the order they were met.
fn distinct<'a>(members: impl Iterator<Item = &'a File>) -> Vec<&'a File> {
    let mut seen: Vec<&File> = Vec::new();
    for file in members {
        if !seen.last().is_some_and(|last| std::ptr::eq(*last, file)) {
            seen.push(file);
        }
    }
    seen
}

/// *Use the most common spelling*: the spelling most files use, written (trimmed) to the
/// files that spell the name otherwise. None when two spellings tie.
fn most_common_spelling(
    tallies: &[Tally<'_, String>],
    change: impl Fn(String) -> FixChange,
) -> Option<super::Fix> {
    let lead = leader(tallies)?;
    let spelling = lead.key.trim().to_owned();
    if spelling.is_empty() {
        return None;
    }
    build_fix(
        FixKind::MostCommonSpelling,
        Some(spelling.clone()),
        tallies
            .iter()
            .filter(|other| other.key != lead.key)
            .flat_map(|other| other.files.iter().copied())
            .map(|file| (file, change(spelling.clone()))),
    )
}
