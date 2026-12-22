//! The checks themselves: pure functions over the rows [`super::load`] read, so a test
//! feeds them rows without an index.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use oxitide_core::AlbumRef;
use xxhash_rust::xxh3::Xxh3;

use super::load::File;
use super::split::{self, Folders};
use super::{
    compilations, genres, names, numbers, CoverFrom, Fix, FixChange, FixEdit, FixKind, Issue,
    IssueKind, Options, Set, ValueCount, ROW_COVERS,
};
use crate::audio_key::LOCAL_SOURCE_KEY;
use crate::base32::base32_encode;
use crate::tags::normalize_name;

/// The files of one album, or of the files of one folder that have no album.
pub(super) struct Group<'a> {
    pub subject: String,
    pub album: Option<AlbumRef>,
    pub label: String,
    /// In album order.
    pub files: Vec<&'a File>,
}

/// Runs every check. `files` may come in any order.
pub(super) fn analyze(mut files: Vec<File>, options: Options) -> Vec<Issue> {
    files.sort_by(|a, b| a.album_id.cmp(&b.album_id).then_with(|| album_order(a, b)));
    let folders = Folders::new(&files);
    let mut issues = Vec::new();

    let mut albums: Vec<Group<'_>> = Vec::new();
    let mut loose: BTreeMap<String, Vec<&File>> = BTreeMap::new();
    let mut start = 0;
    while start < files.len() {
        let id = files[start].album_id.as_deref();
        let mut end = start + 1;
        while end < files.len() && files[end].album_id.as_deref() == id {
            end += 1;
        }
        let run: Vec<&File> = files[start..end].iter().collect();
        match id {
            Some(id) => {
                let album = AlbumRef::new(LOCAL_SOURCE_KEY, id)
                    .expect("the local source key and a hashed album id are always a valid ref");
                albums.push(Group {
                    subject: album.as_str().to_owned(),
                    label: commonest(run.iter().filter_map(|file| file.album_title_text())),
                    album: Some(album),
                    files: run,
                });
            }
            None => {
                for file in run {
                    loose.entry(file.folder_key()).or_default().push(file);
                }
            }
        }
        start = end;
    }

    for group in &albums {
        per_file(group, &mut issues);
        album_checks(group, options, &folders, &mut issues);
    }
    for (key, files) in loose {
        let label = match files.first() {
            Some(file) if file.folder().is_empty() => file.root.clone(),
            Some(file) => file.folder().to_owned(),
            None => String::new(),
        };
        let group = Group {
            subject: hashed("folder", &[&key]),
            album: None,
            label,
            files,
        };
        per_file(&group, &mut issues);
        issues.push(make(
            IssueKind::MissingAlbum,
            &group,
            &group.files,
            Vec::new(),
            None,
        ));
    }
    issues.extend(inconsistent_album_artists(&files, &folders));
    issues.extend(names::near_duplicates(&files, &folders));
    issues.extend(genres::several(&files));
    describe(&mut issues, &files);

    issues.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.subject.cmp(&b.subject))
    });
    issues
}

/// Gives each issue what its row shows besides the label: covers, and for one album who it
/// is by. An album with no album artist and several artists is by nobody in particular.
fn describe(issues: &mut [Issue], files: &[File]) {
    let by_track: HashMap<&str, &File> = files.iter().map(|f| (f.track.as_str(), f)).collect();
    for issue in issues {
        let own: Vec<&File> = issue
            .files
            .iter()
            .filter_map(|track| by_track.get(track.id()).copied())
            .collect();
        let covers = tally(own.iter().filter_map(|file| Some((*file, file.art_ref()?))));
        issue.art = covers
            .into_iter()
            .take(ROW_COVERS)
            .map(|cover| cover.key)
            .collect();
        let one_album = issue.album.is_some() || issue.kind == IssueKind::InconsistentAlbumArtist;
        if one_album && issue.kind != IssueKind::MissingAlbumArtist {
            issue.artist = Some(commonest(own.iter().filter_map(|file| file.by())))
                .filter(|by| !by.is_empty());
        }
    }
}

/// Disc, then track (a file without either last), then where the file is: the order an
/// album plays in.
pub(super) fn album_order(a: &File, b: &File) -> Ordering {
    a.disc_number
        .is_none()
        .cmp(&b.disc_number.is_none())
        .then(a.disc_number.cmp(&b.disc_number))
        .then(a.track_number.is_none().cmp(&b.track_number.is_none()))
        .then(a.track_number.cmp(&b.track_number))
        .then_with(|| (&a.volume, &a.root, &a.path).cmp(&(&b.volume, &b.root, &b.path)))
}

/// A stable id for a key that is too long or too private to be a subject: `<prefix>:`
/// and 26 base32 digits of the XXH3-128 of the parts.
pub(super) fn hashed(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Xxh3::new();
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    format!(
        "{prefix}:{}",
        base32_encode(&hasher.digest128().to_be_bytes())
    )
}

/// The commonest text of `values`; the first one met wins a tie. Empty for none.
pub(super) fn commonest<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for value in values {
        let value = value.trim();
        match counts.iter_mut().find(|(seen, _)| *seen == value) {
            Some((_, count)) => *count += 1,
            None => counts.push((value, 1)),
        }
    }
    let mut best: Option<(&str, usize)> = None;
    for (value, count) in counts {
        if best.is_none_or(|(_, most)| count > most) {
            best = Some((value, count));
        }
    }
    best.map(|(value, _)| value.to_owned()).unwrap_or_default()
}

pub(super) fn make(
    kind: IssueKind,
    group: &Group<'_>,
    files: &[&File],
    values: Vec<ValueCount>,
    fix: Option<Fix>,
) -> Issue {
    Issue {
        kind,
        subject: group.subject.clone(),
        album: group.album.clone(),
        label: group.label.clone(),
        artist: None,
        art: Vec::new(),
        files: files.iter().map(|file| file.track_ref()).collect(),
        values,
        fix,
    }
}

// ---------------------------------------------------------------------------
// Tallies

/// The files that share one value of a field.
pub(super) struct Tally<'a, K> {
    pub key: K,
    pub files: Vec<&'a File>,
}

/// Groups `items` by key, the commonest first (a tie keeps the order the keys were
/// first met in).
pub(super) fn tally<'a, K: Eq + Hash + Clone>(
    items: impl IntoIterator<Item = (&'a File, K)>,
) -> Vec<Tally<'a, K>> {
    let mut at: HashMap<K, usize> = HashMap::new();
    let mut out: Vec<Tally<'a, K>> = Vec::new();
    for (file, key) in items {
        match at.get(&key) {
            Some(&index) => out[index].files.push(file),
            None => {
                at.insert(key.clone(), out.len());
                out.push(Tally {
                    key,
                    files: vec![file],
                });
            }
        }
    }
    out.sort_by_key(|tally| std::cmp::Reverse(tally.files.len()));
    out
}

/// The tally with strictly the most files; none when the top two tie.
pub(super) fn leader<'t, 'a, K>(tallies: &'t [Tally<'a, K>]) -> Option<&'t Tally<'a, K>> {
    let first = tallies.first()?;
    match tallies.get(1) {
        Some(second) if second.files.len() == first.files.len() => None,
        _ => Some(first),
    }
}

pub(super) fn values<K>(
    tallies: &[Tally<'_, K>],
    show: impl Fn(&Tally<'_, K>) -> Option<String>,
) -> Vec<ValueCount> {
    tallies
        .iter()
        .map(|tally| ValueCount {
            value: show(tally),
            count: u32::try_from(tally.files.len()).unwrap_or(u32::MAX),
            files: tally.files.iter().map(|file| file.track_ref()).collect(),
            parts: Vec::new(),
        })
        .collect()
}

/// A fix from `(file, change)` pairs: a file with a `meta:` key is left out and counted.
/// `None` when no file is left.
pub(super) fn build_fix<'a>(
    kind: FixKind,
    value: Option<String>,
    targets: impl IntoIterator<Item = (&'a File, FixChange)>,
) -> Option<Fix> {
    let mut edits = Vec::new();
    let mut skipped_meta = 0_u32;
    for (file, change) in targets {
        if file.is_meta() {
            skipped_meta += 1;
        } else {
            edits.push(FixEdit {
                track: file.track_ref(),
                change,
            });
        }
    }
    (!edits.is_empty()).then_some(Fix {
        kind,
        value,
        edits,
        skipped_meta,
    })
}

// ---------------------------------------------------------------------------
// Per file

fn per_file(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let select = |keep: &dyn Fn(&File) -> bool| -> Vec<&File> {
        group
            .files
            .iter()
            .copied()
            .filter(|file| keep(file))
            .collect()
    };
    for (kind, files) in [
        (
            IssueKind::MissingTitle,
            select(&|file| file.title_text().is_none()),
        ),
        (
            IssueKind::MissingArtist,
            select(&|file| file.artist_text().is_none()),
        ),
        (IssueKind::NotReliable, select(&|file| file.is_meta())),
    ] {
        if !files.is_empty() {
            issues.push(make(kind, group, &files, Vec::new(), None));
        }
    }
}

// ---------------------------------------------------------------------------
// Per album

fn album_checks(group: &Group<'_>, options: Options, folders: &Folders, issues: &mut Vec<Issue>) {
    let flat = flat_folder(group, folders);
    missing_cover(group, options, issues);
    missing_album_artist(group, flat, issues);
    if flat && split::numbers_clash(split::by_artist(&group.files).iter().map(Vec::as_slice)) {
        // Several albums that only look like one: their years, genres and numbers differ
        // because they should. The album artist, once set, parts them.
        return;
    }
    numbers::check(group, issues);
    if group.files.iter().all(|file| file.year.is_none()) {
        issues.push(make(
            IssueKind::MissingYear,
            group,
            &group.files,
            Vec::new(),
            None,
        ));
    }
    inconsistent_year(group, issues);
    inconsistent_genre(group, issues);
    inconsistent_disc_total(group, issues);
    inconsistent_track_total(group, issues);
    compilations::check(group, issues);
}

/// Whether the index made this album from a folder that holds other albums too. An album
/// with no album artist is grouped by its folder and its title, so there it can hold the
/// files of several albums.
fn flat_folder(group: &Group<'_>, folders: &Folders) -> bool {
    group.files.first().is_some_and(|file| {
        file.album_artist_text().is_none() && !folders.is_one_album(&file.folder_key())
    })
}

/// A file with no cover at all, or with only the folder's image (no embedded cover: the
/// index reads the folder image only when there is none to embed, unless V2-D30's
/// option puts the folder first). The fix embeds the folder image in the files that have
/// one.
fn missing_cover(group: &Group<'_>, options: Options, issues: &mut Vec<Issue>) {
    let lacking: Vec<&File> = group
        .files
        .iter()
        .copied()
        .filter(|file| !file.has_art || (file.art_from_folder && !options.prefer_folder_art))
        .collect();
    if lacking.is_empty() {
        return;
    }
    let fix = build_fix(
        FixKind::UseFolderImage,
        None,
        lacking.iter().filter(|file| file.has_art).map(|file| {
            (
                *file,
                FixChange {
                    front_cover: Some(Set::Set(CoverFrom::Folder)),
                    ..FixChange::default()
                },
            )
        }),
    );
    issues.push(make(
        IssueKind::MissingCover,
        group,
        &lacking,
        Vec::new(),
        fix,
    ));
}

/// No album artist on an album whose tracks have more than one artist. The fix names
/// the one artist that is on more than half the album's tracks, when there is one.
///
/// In a flat folder the other files may be another album. When their numbers say they are,
/// the fix is for the artist's own files; when nothing says so, there is no fix.
fn missing_album_artist(group: &Group<'_>, flat: bool, issues: &mut Vec<Issue>) {
    let lacking: Vec<&File> = group
        .files
        .iter()
        .copied()
        .filter(|file| file.album_artist_text().is_none())
        .collect();
    if lacking.is_empty() {
        return;
    }
    // Each file counts an artist once, however often it credits it.
    let mut by_artist: Vec<(&str, Vec<&File>)> = Vec::new();
    for file in &group.files {
        let mut seen: Vec<&str> = Vec::new();
        for credit in &file.credits {
            if seen.contains(&credit.artist.as_str()) {
                continue;
            }
            seen.push(&credit.artist);
            match by_artist.iter_mut().find(|(id, _)| *id == credit.artist) {
                Some((_, files)) => files.push(file),
                None => by_artist.push((&credit.artist, vec![file])),
            }
        }
    }
    if by_artist.len() < 2 {
        return;
    }
    let fix = by_artist
        .iter()
        .find(|(_, files)| files.len() * 2 > group.files.len())
        .and_then(|(id, files)| {
            let name = commonest(
                files
                    .iter()
                    .flat_map(|file| file.credits.iter())
                    .filter(|credit| credit.artist == *id)
                    .map(|credit| credit.name.as_str()),
            );
            if name.is_empty() {
                return None;
            }
            let (own, others): (Vec<&File>, Vec<&File>) = lacking
                .iter()
                .partition(|file| file.credits.iter().any(|credit| credit.artist == *id));
            let targets = if !flat || others.is_empty() {
                &lacking
            } else if split::numbers_clash([own.as_slice(), others.as_slice()]) {
                &own
            } else {
                return None;
            };
            build_fix(
                FixKind::SetAlbumArtist,
                Some(name.clone()),
                targets.iter().map(|file| {
                    (
                        *file,
                        FixChange {
                            album_artist: Some(Set::Set(name.clone())),
                            ..FixChange::default()
                        },
                    )
                }),
            )
        });
    issues.push(make(
        IssueKind::MissingAlbumArtist,
        group,
        &lacking,
        Vec::new(),
        fix,
    ));
}

fn inconsistent_year(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let tallies = tally(group.files.iter().map(|file| (*file, file.year)));
    if tallies.len() < 2 {
        return;
    }
    let fix = leader(&tallies).and_then(|lead| lead.key).and_then(|year| {
        build_fix(
            FixKind::MostCommonValue,
            Some(year.to_string()),
            tallies
                .iter()
                .filter(|other| other.key != Some(year))
                .flat_map(|other| other.files.iter().copied())
                .map(|file| {
                    (
                        file,
                        FixChange {
                            year: Some(Set::Set(year.to_string())),
                            ..FixChange::default()
                        },
                    )
                }),
        )
    });
    issues.push(make(
        IssueKind::InconsistentYear,
        group,
        &group.files,
        values(&tallies, |tally| tally.key.map(|year| year.to_string())),
        fix,
    ));
}

/// Genres are compared as the set a file carries: the same genres in another order are
/// the same value.
fn inconsistent_genre(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let genre_key = |file: &File| {
        let mut genres = file.genres.clone();
        genres.sort();
        genres
    };
    let tallies = tally(group.files.iter().map(|file| (*file, genre_key(file))));
    if tallies.len() < 2 {
        return;
    }
    let fix = leader(&tallies)
        .filter(|lead| !lead.key.is_empty())
        .and_then(|lead| {
            let genres = lead.files[0].genres.clone();
            build_fix(
                FixKind::MostCommonValue,
                Some(genres.join("; ")),
                tallies
                    .iter()
                    .filter(|other| other.key != lead.key)
                    .flat_map(|other| other.files.iter().copied())
                    .map(|file| {
                        (
                            file,
                            FixChange {
                                genres: Some(Set::Set(genres.clone())),
                                ..FixChange::default()
                            },
                        )
                    }),
            )
        });
    issues.push(make(
        IssueKind::InconsistentGenre,
        group,
        &group.files,
        values(&tallies, |tally| {
            (!tally.files[0].genres.is_empty()).then(|| tally.files[0].genres.join("; "))
        }),
        fix,
    ));
}

/// The disc total, among the files that have a disc number (a total cannot stand
/// without one). A fix that would put a total below a file's disc number is not offered.
fn inconsistent_disc_total(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let numbered: Vec<&File> = group
        .files
        .iter()
        .copied()
        .filter(|file| file.disc_number.is_some())
        .collect();
    let tallies = tally(numbered.iter().map(|file| (*file, file.disc_total)));
    if tallies.len() < 2 {
        return;
    }
    let fix = leader(&tallies)
        .and_then(|lead| lead.key)
        .and_then(|total| {
            let targets: Vec<&File> = tallies
                .iter()
                .filter(|other| other.key != Some(total))
                .flat_map(|other| other.files.iter().copied())
                .collect();
            if targets
                .iter()
                .any(|file| file.disc_number.is_some_and(|number| number > total))
            {
                return None;
            }
            build_fix(
                FixKind::MostCommonValue,
                Some(total.to_string()),
                targets.into_iter().map(|file| {
                    (
                        file,
                        FixChange {
                            disc_total: Some(Set::Set(total)),
                            ..FixChange::default()
                        },
                    )
                }),
            )
        });
    issues.push(make(
        IssueKind::InconsistentDiscTotal,
        group,
        &numbered,
        values(&tallies, |tally| tally.key.map(|total| total.to_string())),
        fix,
    ));
}

/// The track total, compared within each disc (discs of different lengths have
/// different totals), among the files that have a track number. One fix covers every
/// inconsistent disc, and is offered only when each of them has a clear commonest total.
fn inconsistent_track_total(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let mut discs: BTreeMap<u32, Vec<&File>> = BTreeMap::new();
    for file in group
        .files
        .iter()
        .filter(|file| file.track_number.is_some())
    {
        discs.entry(file.disc()).or_default().push(file);
    }
    let mut files: Vec<&File> = Vec::new();
    let mut targets: Vec<(&File, u32)> = Vec::new();
    let mut fixable = true;
    let mut totals: Vec<u32> = Vec::new();
    for disc in discs.values() {
        let tallies = tally(disc.iter().map(|file| (*file, file.track_total)));
        if tallies.len() < 2 {
            continue;
        }
        files.extend(disc.iter().copied());
        match leader(&tallies).and_then(|lead| lead.key) {
            Some(total) => {
                totals.push(total);
                for other in tallies.iter().filter(|other| other.key != Some(total)) {
                    targets.extend(other.files.iter().map(|file| (*file, total)));
                }
            }
            None => fixable = false,
        }
    }
    if files.is_empty() {
        return;
    }
    let all = tally(files.iter().map(|file| (*file, file.track_total)));
    let fix = (fixable
        && targets
            .iter()
            .all(|(file, total)| file.track_number.is_none_or(|number| number <= *total)))
    .then(|| {
        let value = match totals.as_slice() {
            [only] => Some(only.to_string()),
            [first, rest @ ..] if rest.iter().all(|total| total == first) => {
                Some(first.to_string())
            }
            _ => None,
        };
        build_fix(
            FixKind::MostCommonValue,
            value,
            targets.iter().map(|(file, total)| {
                (
                    *file,
                    FixChange {
                        track_total: Some(Set::Set(*total)),
                        ..FixChange::default()
                    },
                )
            }),
        )
    })
    .flatten();
    issues.push(make(
        IssueKind::InconsistentTrackTotal,
        group,
        &files,
        values(&all, |tally| tally.key.map(|total| total.to_string())),
        fix,
    ));
}

/// The album artist of the files of one folder that share an album title: the index
/// splits such files into several albums when their album artists differ (an album
/// is grouped by its album artist), so this is the "one album, two album artists" the
/// user sees. Spelling-only differences are a near-duplicate album artist instead; this
/// reports a real difference, or a missing album artist on some files.
///
/// In a folder that holds several albums, only files that name the same artist are looked
/// at together (`split`).
fn inconsistent_album_artists(files: &[File], folders: &Folders) -> Vec<Issue> {
    let mut groups: HashMap<(String, String), Vec<&File>> = HashMap::new();
    for file in files {
        if let Some(title) = file.album_title_text() {
            groups
                .entry((file.folder_key(), normalize_name(title)))
                .or_default()
                .push(file);
        }
    }
    let mut issues = Vec::new();
    for ((folder, title), mut group) in groups {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|a, b| album_order(a, b));
        if folders.is_one_album(&folder) {
            issues.extend(split_album(group, &[&folder, &title], false));
        } else {
            for part in split::by_artist(&group) {
                issues.extend(split_album(part, &[&folder, &title], true));
            }
        }
    }
    issues
}

/// The issue of one album whose files name different album artists; none when they agree.
/// `key` is the folder and the title. In a flat folder, files whose numbers clash are two
/// albums and no issue, and the fix is offered only when every file it changes is by the
/// artist it writes. Elsewhere a clash only takes the fix away.
fn split_album(files: Vec<&File>, key: &[&str], flat: bool) -> Option<Issue> {
    let tallies = tally(files.iter().map(|file| (*file, file.album_artist_loose())));
    if tallies.len() < 2 {
        return None;
    }
    let clash = split::numbers_clash(tallies.iter().map(|tally| tally.files.as_slice()));
    if clash && flat {
        return None;
    }
    let others = |lead: &Tally<'_, String>| -> Vec<&File> {
        tallies
            .iter()
            .filter(|other| other.key != lead.key)
            .flat_map(|other| other.files.iter().copied())
            .collect()
    };
    let fix = leader(&tallies)
        .filter(|lead| !clash && !lead.key.is_empty())
        .map(|lead| (lead, others(lead)))
        .filter(|(lead, others)| {
            !flat
                || others
                    .iter()
                    .all(|file| file.first_artist().as_ref() == Some(&lead.key))
        })
        .and_then(|(lead, others)| {
            let name = commonest(
                lead.files
                    .iter()
                    .filter_map(|file| file.album_artist_text()),
            );
            build_fix(
                FixKind::MostCommonValue,
                Some(name.clone()),
                others.into_iter().map(|file| {
                    (
                        file,
                        FixChange {
                            album_artist: Some(Set::Set(name.clone())),
                            ..FixChange::default()
                        },
                    )
                }),
            )
        });
    // A flat folder can have several such albums of one title: the artist tells them apart.
    let mut artists = tallies.iter().map(|tally| tally.key.as_str());
    let subject = match artists.find(|artist| flat && !artist.is_empty()) {
        Some(artist) => hashed("albumdir", &[key[0], key[1], artist]),
        None => hashed("albumdir", key),
    };
    let shown = values(&tallies, |tally| {
        tally.files[0]
            .album_artist_text()
            .map(|text| text.trim().to_owned())
    });
    let group = Group {
        subject,
        album: None,
        label: commonest(files.iter().filter_map(|file| file.album_title_text())),
        files,
    };
    Some(make(
        IssueKind::InconsistentAlbumArtist,
        &group,
        &group.files,
        shown,
        fix,
    ))
}
