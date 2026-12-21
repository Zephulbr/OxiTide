//! Names that are one name written two ways (`Beatles` / `beatles ` / `The Beatles`),
//! across the library.
//!
//! A name's *loose key* is what is left of it without its spelling: the normalised form
//! (`tags::normalize_name`) with no accents on Latin letters, no apostrophes, every other
//! punctuation mark a space (`Punk-Rock` is `Punk Rock`), `&` and a lone `+` read as "and",
//! and no leading "The" (nor a trailing ", The"). `AC/DC` and `ACDC` stay apart, since
//! no letters are joined. A name with fewer than two letters or digits left keeps its marks:
//! `!!!` and `+` are names. The key only ever proposes; the index groups by the normalised
//! name, and nothing is written before the user has seen it.
//!
//! The same loose key with two or more different spellings is one issue, with the
//! spellings and their files. Two files that spell a name the same way are not an issue,
//! whatever else they have in common.

use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

use super::analyze::{build_fix, hashed, leader, tally, values, Tally};
use super::genres as several;
use super::load::File;
use super::split::Folders;
use super::{FixChange, FixKind, Issue, IssueKind, Set};
use crate::tags::normalize_name;

/// The loose key of a name; see the module doc.
pub(super) fn loose(name: &str) -> String {
    let normal = normalize_name(name);
    let mut spaced = String::with_capacity(normal.len());
    for c in without_accents(&normal) {
        match c {
            '\'' | '`' | '\u{b4}' | '\u{2bc}' | '\u{2018}' | '\u{2019}' => {}
            '&' => spaced.push_str(" and "),
            '+' => spaced.push('+'),
            c if is_mark(c) => spaced.push(' '),
            c => spaced.push(c),
        }
    }
    let mut words: Vec<&str> = spaced
        .split_whitespace()
        .map(|word| if word == "+" { "and" } else { word })
        .collect();
    if words.len() > 1 {
        if normal.ends_with(", the") {
            words.pop();
        } else if words[0] == "the" {
            words.remove(0);
        }
    }
    let key: String = words.join(" ").nfc().collect();
    if key.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
        return key;
    }
    let trimmed = normal.trim_end_matches(|c: char| c.is_whitespace() || is_mark(c));
    if trimmed.is_empty() {
        normal
    } else {
        trimmed.to_owned()
    }
}

/// Punctuation that separates words.
fn is_mark(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '\u{b7}' | '\u{ab}' | '\u{bb}' | '\u{2010}'..='\u{2015}' | '\u{2018}'..='\u{201f}'
                | '\u{2026}' | '\u{3001}' | '\u{3002}' | '\u{30fb}'
        )
}

/// `name` decomposed, without the accents on its Latin letters. A mark on any other letter
/// stays: in Japanese or Cyrillic it makes another letter.
fn without_accents(name: &str) -> impl Iterator<Item = char> + '_ {
    let mut latin = false;
    name.nfd().filter(move |c| {
        if ('\u{300}'..='\u{36f}').contains(c) {
            return !latin;
        }
        latin = c.is_ascii_alphabetic();
        true
    })
}

/// The four library-wide checks. `files` is in album order.
pub(super) fn near_duplicates(files: &[File], folders: &Folders) -> Vec<Issue> {
    let mut album_artists = album_artists(files);
    let mut artists = artists(files);
    join_artists(&mut artists, &mut album_artists);
    let mut issues = album_artists;
    album_titles(files, folders, &mut issues);
    issues.append(&mut artists);
    genres(files, &mut issues);
    issues
}

/// One name written two ways as the artist and the album artist of the same files is one
/// problem: the album artist's change joins the artist's, and its row goes.
fn join_artists(artists: &mut [Issue], album_artists: &mut Vec<Issue>) {
    for issue in artists {
        let Some(at) = album_artists
            .iter()
            .position(|other| other.subject == issue.subject)
        else {
            continue;
        };
        let (Some(fix), Some(other)) = (&mut issue.fix, &album_artists[at].fix) else {
            continue;
        };
        let place: HashMap<_, _> = fix
            .edits
            .iter()
            .enumerate()
            .map(|(index, edit)| (edit.track.clone(), index))
            .collect();
        if fix.value != other.value || !other.edits.iter().all(|e| place.contains_key(&e.track)) {
            continue;
        }
        for edit in &other.edits {
            fix.edits[place[&edit.track]].change.album_artist = edit.change.album_artist.clone();
        }
        fix.skipped_meta = fix.skipped_meta.max(other.skipped_meta);
        album_artists.remove(at);
    }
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
fn album_artists(files: &[File]) -> Vec<Issue> {
    let mut issues = Vec::new();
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
    issues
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

/// Track artists, by the names the files credit them under. The fix writes the commonest
/// spelling to the others, but only when each of those credits that one artist: a file
/// that credits several is for the editor, where its whole list can be looked at.
fn artists(files: &[File]) -> Vec<Issue> {
    let groups = by_loose(files.iter().flat_map(|file| {
        file.credits
            .iter()
            .map(move |credit| (loose(&credit.name), (file, credit.name.clone())))
    }));
    let mut issues = Vec::new();
    for (key, members) in groups {
        let tallies = tally(members.iter().map(|(file, name)| (*file, name.clone())));
        if tallies.len() < 2 {
            continue;
        }
        let alone = tallies
            .iter()
            .skip(1)
            .all(|other| other.files.iter().all(|file| file.credits.len() == 1));
        let fix = alone
            .then(|| {
                most_common_spelling(&tallies, |name| FixChange {
                    artists: Some(Set::Set(vec![name])),
                    ..FixChange::default()
                })
            })
            .flatten();
        let label = tallies[0].key.trim().to_owned();
        let ordered = distinct(members.iter().map(|(file, _)| *file));
        issues.push(group_issue(
            IssueKind::NearDuplicateArtist,
            key,
            label,
            ordered,
            &tallies,
            fix,
        ));
    }
    issues
}

/// Genres, across the library. A value that lists several genres in one ("Pop, Rock") is
/// not a spelling of anything and is left out (`genres::several` reports it). The fix writes each file its own genres
/// with the commonest spelling in place of the others, once.
fn genres(files: &[File], issues: &mut Vec<Issue>) {
    let groups = by_loose(files.iter().flat_map(|file| {
        file.genres
            .iter()
            .filter(|genre| several::parts(genre).is_none())
            .map(move |genre| (loose(genre), (file, genre.clone())))
    }));
    for (key, members) in groups {
        let tallies = tally(members.iter().map(|(file, genre)| (*file, genre.clone())));
        if tallies.len() < 2 {
            continue;
        }
        let ordered = distinct(members.iter().map(|(file, _)| *file));
        let fix = leader(&tallies).and_then(|lead| {
            let variants: HashSet<&str> = tallies
                .iter()
                .filter(|other| other.key != lead.key)
                .map(|other| other.key.as_str())
                .collect();
            let respelled = |file: &File| {
                let mut genres: Vec<String> = Vec::new();
                for genre in &file.genres {
                    let genre = if variants.contains(genre.as_str()) {
                        &lead.key
                    } else {
                        genre
                    };
                    if !genres.contains(genre) {
                        genres.push(genre.clone());
                    }
                }
                FixChange {
                    genres: Some(Set::Set(genres)),
                    ..FixChange::default()
                }
            };
            build_fix(
                FixKind::MostCommonSpelling,
                Some(lead.key.clone()),
                ordered
                    .iter()
                    .filter(|file| {
                        file.genres
                            .iter()
                            .any(|genre| variants.contains(genre.as_str()))
                    })
                    .map(|file| (*file, respelled(file))),
            )
        });
        let label = tallies[0].key.clone();
        issues.push(group_issue(
            IssueKind::NearDuplicateGenre,
            key,
            label,
            ordered,
            &tallies,
            fix,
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
        artist: None,
        art: Vec::new(),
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
