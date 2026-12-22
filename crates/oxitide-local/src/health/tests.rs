//! The checks over rows built by hand (no index needed), then the whole pass over a
//! real index: the primary copy only, the credits, `meta:` keys and the timing.

use super::analyze::analyze;
use super::load::{Credit, File};
use super::names::loose;
use super::numbers::natural;
use super::*;

// ---------------------------------------------------------------------------
// Fixtures

/// A clean track: every field the checks look at is present.
fn track(album: &str, number: u32) -> File {
    File {
        track: format!("p{album}{number:02}"),
        volume: "vol".to_owned(),
        root: "Music".to_owned(),
        path: format!("Artist/{album}/{number:02} Song.flac"),
        title: Some(format!("Song {number}")),
        artist: Some("Artist".to_owned()),
        album_id: Some(format!("b{album}")),
        album_title: Some(album.to_owned()),
        album_artist: Some("Artist".to_owned()),
        track_number: Some(number),
        track_total: Some(10),
        disc_number: Some(1),
        disc_total: Some(1),
        year: Some(2001),
        genres: vec!["Rock".to_owned()],
        has_art: true,
        art: Some(format!("art{album}")),
        art_from_folder: false,
        compilation: false,
        credits: vec![credit("a-artist", "Artist")],
    }
}

fn credit(id: &str, name: &str) -> Credit {
    Credit {
        artist: id.to_owned(),
        name: name.to_owned(),
    }
}

/// `count` clean tracks of one album.
fn album(name: &str, count: u32) -> Vec<File> {
    (1..=count).map(|number| track(name, number)).collect()
}

fn run(files: Vec<File>) -> Vec<Issue> {
    analyze(files, Options::default())
}

/// The issues that are more than hints (a clean "Greatest Hits" still gets one).
fn without_hints(issues: Vec<Issue>) -> Vec<Issue> {
    issues
        .into_iter()
        .filter(|issue| !issue.kind.is_hint())
        .collect()
}

fn of_kind(issues: &[Issue], kind: IssueKind) -> Vec<&Issue> {
    issues.iter().filter(|issue| issue.kind == kind).collect()
}

/// The one issue of `kind`; the test fails when there is none or several.
fn only(issues: &[Issue], kind: IssueKind) -> &Issue {
    let found = of_kind(issues, kind);
    assert_eq!(found.len(), 1, "{kind:?} in {issues:#?}");
    found[0]
}

fn refs(issue: &Issue) -> Vec<&str> {
    issue.files.iter().map(|file| file.id()).collect()
}

/// A fix's edits as `(file id, change)`.
fn edits(fix: &Fix) -> Vec<(String, FixChange)> {
    fix.edits
        .iter()
        .map(|edit| (edit.track.id().to_owned(), edit.change.clone()))
        .collect()
}

fn set_number(value: u32) -> FixChange {
    FixChange {
        track_number: Some(Set::Set(value)),
        ..FixChange::default()
    }
}

fn set_total(value: u32) -> FixChange {
    FixChange {
        track_total: Some(Set::Set(value)),
        ..FixChange::default()
    }
}

fn set_disc_total(value: u32) -> FixChange {
    FixChange {
        disc_total: Some(Set::Set(value)),
        ..FixChange::default()
    }
}

fn set_year(value: &str) -> FixChange {
    FixChange {
        year: Some(Set::Set(value.to_owned())),
        ..FixChange::default()
    }
}

fn album_artist(value: &str) -> FixChange {
    FixChange {
        album_artist: Some(Set::Set(value.to_owned())),
        ..FixChange::default()
    }
}

fn album_title(value: &str) -> FixChange {
    FixChange {
        album: Some(Set::Set(value.to_owned())),
        ..FixChange::default()
    }
}

fn folder_cover() -> FixChange {
    FixChange {
        front_cover: Some(Set::Set(CoverFrom::Folder)),
        ..FixChange::default()
    }
}

// ---------------------------------------------------------------------------
// The checks

#[test]
fn a_clean_album_has_no_issue() {
    assert_eq!(run(album("One", 5)), Vec::new());
}

#[test]
fn a_file_with_no_title_or_artist_is_listed_by_album() {
    let mut files = album("One", 4);
    files[1].title = None;
    files[2].title = Some("   ".to_owned());
    files[3].artist = None;
    let issues = run(files);
    let title = only(&issues, IssueKind::MissingTitle);
    assert_eq!(refs(title), ["pOne02", "pOne03"]);
    assert_eq!(title.subject, "local:bOne");
    assert_eq!(title.album.as_ref().map(|album| album.id()), Some("bOne"));
    assert_eq!(title.label, "One");
    assert_eq!(refs(only(&issues, IssueKind::MissingArtist)), ["pOne04"]);
    assert_eq!(issues.len(), 2);
}

#[test]
fn files_with_no_album_are_listed_by_folder() {
    let mut a = track("X", 1);
    let mut b = track("X", 2);
    for file in [&mut a, &mut b] {
        file.album_id = None;
        file.album_title = None;
        file.album_artist = None;
        file.path = format!("Singles/{}", file.file_name());
        file.title = None;
    }
    // Another folder's loose file is its own group.
    let mut c = track("Y", 1);
    c.album_id = None;
    c.album_title = None;
    c.album_artist = None;
    c.path = "Other/one.flac".to_owned();

    let issues = run(vec![a, b, c]);
    let albums = of_kind(&issues, IssueKind::MissingAlbum);
    assert_eq!(albums.len(), 2);
    let singles = albums
        .iter()
        .find(|issue| issue.label == "Singles")
        .expect("the Singles folder");
    assert_eq!(refs(singles), ["pX01", "pX02"]);
    assert!(
        singles.subject.starts_with("folder:"),
        "{}",
        singles.subject
    );
    assert_eq!(singles.album, None);
    assert_ne!(albums[0].subject, albums[1].subject);
    // The title check runs on loose files too; the album-only ones do not.
    assert_eq!(of_kind(&issues, IssueKind::MissingTitle).len(), 1);
    assert!(of_kind(&issues, IssueKind::MissingCover).is_empty());
    assert!(of_kind(&issues, IssueKind::MissingTrackNumber).is_empty());
}

#[test]
fn a_cover_is_missing_with_no_image_or_with_only_the_folders() {
    let mut files = album("One", 4);
    files[0].has_art = false;
    files[1].art_from_folder = true;
    files[2].art_from_folder = true;
    let issues = run(files.clone());
    let cover = only(&issues, IssueKind::MissingCover);
    assert_eq!(refs(cover), ["pOne01", "pOne02", "pOne03"]);
    let fix = cover
        .fix
        .as_ref()
        .expect("a fix for the files with a folder image");
    assert_eq!(fix.kind, FixKind::UseFolderImage);
    assert_eq!(fix.value, None);
    assert_eq!(
        edits(fix),
        vec![
            ("pOne02".to_owned(), folder_cover()),
            ("pOne03".to_owned(), folder_cover()),
        ]
    );

    // With the folder image preferred, a folder cover says nothing about the embedded
    // one: only the file with no image at all is reported, and it has no fix.
    let preferred = analyze(
        files,
        Options {
            prefer_folder_art: true,
        },
    );
    let cover = only(&preferred, IssueKind::MissingCover);
    assert_eq!(refs(cover), ["pOne01"]);
    assert_eq!(cover.fix, None);
}

#[test]
fn missing_track_numbers_get_the_numbers_after_the_last_without_moving_any() {
    let mut files = album("One", 5);
    // 1, 2, 4 (a gap), and two files with none.
    files[2].track_number = None;
    files[3].track_number = Some(4);
    files[4].track_number = None;
    files[2].path = "Artist/One/b.flac".to_owned();
    files[4].path = "Artist/One/a.flac".to_owned();
    for file in &mut files {
        file.track_total = None;
    }
    let issues = run(files);
    let missing = only(&issues, IssueKind::MissingTrackNumber);
    assert_eq!(missing.files.len(), 2);
    let fix = missing.fix.as_ref().unwrap();
    assert_eq!(fix.kind, FixKind::NumberInOrder);
    assert_eq!(
        edits(fix),
        vec![
            ("pOne05".to_owned(), set_number(5)),
            ("pOne03".to_owned(), set_number(6)),
        ],
        "a.flac before b.flac, after the highest number; 4 stays 4"
    );
}

#[test]
fn duplicate_track_numbers_renumber_the_disc_and_list_only_what_changes() {
    let mut files = album("One", 5);
    for file in &mut files {
        file.track_total = None;
    }
    files[3].track_number = Some(3); // 1, 2, 3, 3, 5
    files[3].path = "Artist/One/03 Song b.flac".to_owned();
    files[2].path = "Artist/One/03 Song a.flac".to_owned();
    let issues = run(files);
    let duplicates = only(&issues, IssueKind::DuplicateTrackNumber);
    assert_eq!(refs(duplicates), ["pOne03", "pOne04"]);
    let fix = duplicates.fix.as_ref().unwrap();
    // 1, 2, 3, 3, 5 numbered in order is 1..5: file 5 stays 5, so it is not an edit.
    assert_eq!(edits(fix), vec![("pOne04".to_owned(), set_number(4))]);
}

#[test]
fn numbering_in_order_moves_the_numbers_after_a_duplicate_up() {
    let mut files = album("One", 4);
    for file in &mut files {
        file.track_total = None;
    }
    files[2].track_number = Some(2); // 1, 2, 2, 3
    files[3].track_number = Some(3);
    files[1].path = "Artist/One/a.flac".to_owned();
    files[2].path = "Artist/One/b.flac".to_owned();
    let issues = run(files);
    let fix = only(&issues, IssueKind::DuplicateTrackNumber)
        .fix
        .as_ref()
        .unwrap();
    // Numbered in order the album is 1, 2, 3, 4: the second 2 and the 3 move up.
    assert_eq!(
        edits(fix),
        vec![
            ("pOne03".to_owned(), set_number(3)),
            ("pOne04".to_owned(), set_number(4)),
        ]
    );
}

#[test]
fn a_disc_is_numbered_on_its_own_and_a_missing_disc_number_is_disc_one() {
    let mut files = album("One", 4);
    for file in &mut files {
        file.track_total = None;
    }
    files[2].disc_number = Some(2);
    files[3].disc_number = Some(2);
    files[2].track_number = Some(1);
    files[3].track_number = Some(1); // disc 2 has two track 1s
    let issues = run(files);
    let duplicates = only(&issues, IssueKind::DuplicateTrackNumber);
    assert_eq!(refs(duplicates), ["pOne03", "pOne04"]);
    assert_eq!(
        edits(duplicates.fix.as_ref().unwrap()),
        vec![("pOne04".to_owned(), set_number(2))]
    );

    let mut files = album("One", 3);
    files[0].disc_number = None;
    files[1].disc_number = Some(1);
    files[1].track_number = Some(1);
    assert_eq!(
        refs(only(&run(files), IssueKind::DuplicateTrackNumber)),
        ["pOne02", "pOne01"],
        "no disc number counts as disc 1 (and sorts after the numbered discs)"
    );
}

#[test]
fn numbering_that_would_pass_a_total_is_not_offered_as_a_fix() {
    let mut files = album("One", 3);
    for file in &mut files {
        file.track_total = Some(3);
    }
    files[2].track_number = Some(2); // 1, 2, 2: the third file would become 3, within 3
    assert!(only(&run(files.clone()), IssueKind::DuplicateTrackNumber)
        .fix
        .is_some());
    for file in &mut files {
        file.track_total = Some(2); // the third would become 3 > 2
    }
    assert_eq!(only(&run(files), IssueKind::DuplicateTrackNumber).fix, None);
}

#[test]
fn a_missing_album_artist_names_the_artist_on_more_than_half_the_tracks() {
    let mut files = album("One", 5);
    for (index, file) in files.iter_mut().enumerate() {
        file.album_artist = None;
        file.album_id = Some("bFolder".to_owned());
        if index >= 3 {
            file.credits = vec![credit("a-other", "Other")];
        }
    }
    let issues = run(files.clone());
    let missing = only(&issues, IssueKind::MissingAlbumArtist);
    assert_eq!(missing.files.len(), 5);
    let fix = missing.fix.as_ref().expect("Artist is on 3 of 5");
    assert_eq!(fix.kind, FixKind::SetAlbumArtist);
    assert_eq!(fix.value.as_deref(), Some("Artist"));
    assert_eq!(fix.edits.len(), 5);
    assert_eq!(fix.edits[0].change, album_artist("Artist"));

    // Two of four is not more than half: no clear answer.
    files.pop();
    files[2].credits = vec![credit("a-other", "Other")];
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::MissingAlbumArtist).fix, None);
}

#[test]
fn an_album_by_one_artist_does_not_need_an_album_artist() {
    let mut files = album("One", 3);
    for file in &mut files {
        file.album_artist = None;
    }
    assert_eq!(run(files), Vec::new());
}

#[test]
fn inconsistent_values_show_each_value_with_its_files_and_fix_toward_the_commonest() {
    let mut files = album("One", 5);
    files[0].year = Some(1999);
    files[4].year = None;
    files[1].genres = vec!["Jazz".to_owned()];
    files[2].genres = vec!["Rock".to_owned(), "Jazz".to_owned()];
    files[3].genres = vec!["Jazz".to_owned(), "Rock".to_owned()]; // the same set as #2
    let issues = run(files);

    let year = only(&issues, IssueKind::InconsistentYear);
    let shown: Vec<(Option<&str>, u32)> = year
        .values
        .iter()
        .map(|value| (value.value.as_deref(), value.count))
        .collect();
    assert_eq!(shown, [(Some("2001"), 3), (Some("1999"), 1), (None, 1)]);
    assert_eq!(year.values[0].files.len(), 3);
    let fix = year.fix.as_ref().unwrap();
    assert_eq!(fix.kind, FixKind::MostCommonValue);
    assert_eq!(fix.value.as_deref(), Some("2001"));
    assert_eq!(
        edits(fix),
        vec![
            ("pOne01".to_owned(), set_year("2001")),
            ("pOne05".to_owned(), set_year("2001")),
        ]
    );

    let genre = only(&issues, IssueKind::InconsistentGenre);
    // Rock on 2 files, Jazz on 1, and {Rock, Jazz} on 2: the two orders are one value,
    // which ties with Rock, so there is no commonest value.
    let shown: Vec<(Option<&str>, u32)> = genre
        .values
        .iter()
        .map(|value| (value.value.as_deref(), value.count))
        .collect();
    assert_eq!(
        shown,
        [
            (Some("Rock"), 2),
            (Some("Rock; Jazz"), 2),
            (Some("Jazz"), 1)
        ]
    );
    assert_eq!(genre.fix, None);
}

#[test]
fn the_commonest_genre_set_is_written_in_the_order_its_files_have_it() {
    let mut files = album("One", 4);
    files[0].genres = vec!["Rock".to_owned(), "Pop".to_owned()];
    files[1].genres = vec!["Pop".to_owned(), "Rock".to_owned()];
    files[2].genres = vec!["Rock".to_owned(), "Pop".to_owned()];
    let issues = run(files);
    let fix = only(&issues, IssueKind::InconsistentGenre)
        .fix
        .as_ref()
        .unwrap();
    assert_eq!(fix.value.as_deref(), Some("Rock; Pop"));
    // Files 1 to 3 carry the same set in two orders; only the file with another set
    // changes, and it gets the order of the first file that has the commonest set.
    assert_eq!(
        edits(fix),
        vec![(
            "pOne04".to_owned(),
            FixChange {
                genres: Some(Set::Set(vec!["Rock".to_owned(), "Pop".to_owned()])),
                ..FixChange::default()
            }
        )]
    );
}

#[test]
fn a_tie_has_no_commonest_value_and_so_no_fix() {
    let mut files = album("One", 4);
    files[0].year = Some(1999);
    files[1].year = Some(1999);
    let issues = run(files);
    let year = only(&issues, IssueKind::InconsistentYear);
    assert_eq!(year.values.len(), 2);
    assert_eq!(year.fix, None);
}

#[test]
fn an_album_with_no_year_at_all_is_missing_it_and_does_not_differ() {
    let mut files = album("One", 3);
    for file in &mut files {
        file.year = None;
    }
    let issues = run(files.clone());
    assert_eq!(issues.len(), 1, "{issues:#?}");
    let missing = only(&issues, IssueKind::MissingYear);
    assert_eq!(missing.files.len(), 3);
    assert_eq!(missing.fix, None);

    files[0].year = Some(1968);
    let issues = run(files);
    assert!(of_kind(&issues, IssueKind::MissingYear).is_empty());
    only(&issues, IssueKind::InconsistentYear);
}

#[test]
fn a_missing_year_is_never_the_value_a_fix_writes() {
    let mut files = album("One", 5);
    for file in files.iter_mut().take(3) {
        file.year = None;
    }
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::InconsistentYear).fix, None);
}

#[test]
fn disc_totals_are_compared_among_files_with_a_disc_number() {
    let mut files = album("One", 5);
    files[0].disc_total = Some(2);
    files[4].disc_number = None;
    files[4].disc_total = None;
    let issues = run(files.clone());
    let total = only(&issues, IssueKind::InconsistentDiscTotal);
    assert_eq!(
        total.files.len(),
        4,
        "the file with no disc number is not compared"
    );
    assert_eq!(
        edits(total.fix.as_ref().unwrap()),
        vec![("pOne01".to_owned(), set_disc_total(1))]
    );

    // A disc number above the commonest total: the editor would refuse it.
    files[0].disc_number = Some(2);
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::InconsistentDiscTotal).fix, None);
}

#[test]
fn track_totals_are_compared_within_a_disc() {
    // Disc 1 has 4 tracks, disc 2 has 3: different totals are right.
    let mut files = album("One", 7);
    for (index, file) in files.iter_mut().enumerate() {
        if index < 4 {
            file.disc_number = Some(1);
            file.track_number = Some(index as u32 + 1);
            file.track_total = Some(4);
        } else {
            file.disc_number = Some(2);
            file.track_number = Some(index as u32 - 3);
            file.track_total = Some(3);
        }
    }
    assert_eq!(run(files.clone()), Vec::new());

    files[1].track_total = Some(9); // disc 1: 4, 9, 4, 4
    let issues = run(files.clone());
    let total = only(&issues, IssueKind::InconsistentTrackTotal);
    assert_eq!(total.files.len(), 4, "only the disc that disagrees");
    let fix = total.fix.as_ref().unwrap();
    assert_eq!(fix.value.as_deref(), Some("4"));
    assert_eq!(edits(fix), vec![("pOne02".to_owned(), set_total(4))]);

    // A tie on a disc: no fix.
    files[2].track_total = Some(9);
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::InconsistentTrackTotal).fix, None);
}

#[test]
fn the_files_of_a_folder_with_one_album_title_and_two_album_artists_are_one_issue() {
    let mut files = Vec::new();
    for number in 1..=4 {
        let mut file = track("Hits", number);
        file.path = format!("Folder/{number:02} Song.flac");
        // Three say "Queen"; one says nothing, so the index puts it in another album.
        if number == 4 {
            file.album_artist = None;
            file.album_id = Some("bHitsFolder".to_owned());
        } else {
            file.album_artist = Some("Queen".to_owned());
        }
        files.push(file);
    }
    let issues = run(files);
    let split = only(&issues, IssueKind::InconsistentAlbumArtist);
    assert_eq!(refs(split), ["pHits01", "pHits02", "pHits03", "pHits04"]);
    assert!(split.subject.starts_with("albumdir:"));
    assert_eq!(split.album, None);
    assert_eq!(split.label, "Hits");
    let shown: Vec<(Option<&str>, u32)> = split
        .values
        .iter()
        .map(|value| (value.value.as_deref(), value.count))
        .collect();
    assert_eq!(shown, [(Some("Queen"), 3), (None, 1)]);
    let fix = split.fix.as_ref().unwrap();
    assert_eq!(fix.value.as_deref(), Some("Queen"));
    assert_eq!(
        edits(fix),
        vec![("pHits04".to_owned(), album_artist("Queen"))]
    );
}

#[test]
fn a_spelling_difference_of_the_album_artist_is_not_a_split_album() {
    let mut files = album("One", 3);
    files[2].album_artist = Some("artist ".to_owned());
    let issues = run(files);
    assert!(of_kind(&issues, IssueKind::InconsistentAlbumArtist).is_empty());
    only(&issues, IssueKind::NearDuplicateAlbumArtist);
}

/// `count` tracks by `artist` on `title`, all in one folder with whatever else is there.
fn in_flat_folder(artist: &str, title: &str, count: u32, album_artist: bool) -> Vec<File> {
    (1..=count)
        .map(|number| {
            let mut file = track(title, number);
            file.track = format!("p{artist}{title}{number:02}");
            file.path = format!("{artist} - {title} - {number:02}.flac");
            file.artist = Some(artist.to_owned());
            file.credits = vec![credit(&format!("a-{artist}"), artist)];
            if album_artist {
                file.album_id = Some(format!("b{artist}{title}"));
                file.album_artist = Some(artist.to_owned());
            } else {
                // With no album artist the index groups by folder and title.
                file.album_id = Some(format!("bfolder{title}"));
                file.album_artist = None;
            }
            file
        })
        .collect()
}

#[test]
fn two_bands_with_one_album_title_in_a_flat_folder_are_two_albums() {
    let files = [
        in_flat_folder("Aerosmith", "Greatest Hits", 6, true),
        in_flat_folder("Kansas", "Greatest Hits", 4, true),
        in_flat_folder("Kansas", "Leftoverture", 4, true),
    ]
    .concat();
    assert_eq!(without_hints(run(files)), Vec::new());
}

#[test]
fn a_flat_folder_with_no_clash_never_writes_one_artist_to_anothers_files() {
    // Five tracks of one and a stray track of the other, with numbers that do not clash.
    let mut stray = in_flat_folder("Kansas", "Greatest Hits", 9, true).split_off(8);
    let files = [
        in_flat_folder("Aerosmith", "Greatest Hits", 5, true),
        stray.clone(),
        in_flat_folder("Kansas", "Leftoverture", 4, true),
    ]
    .concat();
    assert_eq!(without_hints(run(files)), Vec::new());

    // A duet credited to the other one first ties the two together: still no fix.
    stray[0].credits = vec![
        credit("a-Aerosmith", "Aerosmith"),
        credit("a-Kansas", "Kansas"),
    ];
    let mut second = in_flat_folder("Kansas", "Greatest Hits", 8, true).split_off(7);
    second.append(&mut stray);
    let files = [
        in_flat_folder("Aerosmith", "Greatest Hits", 5, true),
        second,
        in_flat_folder("Kansas", "Leftoverture", 4, true),
    ]
    .concat();
    let issues = run(files);
    assert_eq!(
        only(&issues, IssueKind::InconsistentAlbumArtist).fix,
        None,
        "track 8 is by Kansas"
    );
}

#[test]
fn an_album_split_in_a_flat_folder_is_found_among_its_artists_files_only() {
    let mut kansas = in_flat_folder("Kansas", "Greatest Hits", 4, true);
    kansas[3].album_artist = None;
    kansas[3].album_id = Some("bfolderGreatest Hits".to_owned());
    let issues = run([
        in_flat_folder("Aerosmith", "Greatest Hits", 6, true),
        kansas,
        in_flat_folder("Kansas", "Leftoverture", 4, true),
    ]
    .concat());
    let split = only(&issues, IssueKind::InconsistentAlbumArtist);
    assert_eq!(split.files.len(), 4, "Aerosmith's files are not in it");
    let fix = split.fix.as_ref().unwrap();
    assert_eq!(fix.value.as_deref(), Some("Kansas"));
    assert_eq!(
        edits(fix),
        vec![("pKansasGreatest Hits04".to_owned(), album_artist("Kansas"))]
    );
}

#[test]
fn split_albums_of_one_title_in_a_flat_folder_have_subjects_of_their_own() {
    let mut files = in_flat_folder("Kansas", "Leftoverture", 2, true);
    for artist in ["Aerosmith", "Kansas"] {
        let mut album = in_flat_folder(artist, "Greatest Hits", 4, true);
        album[3].album_artist = None;
        files.extend(album);
    }
    let issues = run(files);
    let split = of_kind(&issues, IssueKind::InconsistentAlbumArtist);
    assert_eq!(split.len(), 2);
    assert_ne!(split[0].subject, split[1].subject);
}

#[test]
fn an_album_with_no_album_artist_in_a_flat_folder_can_be_several() {
    // The index makes one album of both bands' files: no album artist, one folder, one title.
    let mut kansas = in_flat_folder("Kansas", "Greatest Hits", 4, false);
    for file in &mut kansas {
        file.year = Some(1984);
        file.genres = vec!["Prog".to_owned()];
        file.track_total = Some(4);
    }
    let issues = run([
        in_flat_folder("Aerosmith", "Greatest Hits", 6, false),
        kansas,
        in_flat_folder("Kansas", "Leftoverture", 4, true),
    ]
    .concat());
    // Not "year differs" or "duplicate track numbers", whose fixes would write one band's
    // values to the other's files.
    assert_eq!(issues.len(), 1, "{issues:#?}");
    let missing = only(&issues, IssueKind::MissingAlbumArtist);
    assert_eq!(missing.files.len(), 10);
    let fix = missing.fix.as_ref().unwrap();
    assert_eq!(fix.value.as_deref(), Some("Aerosmith"));
    assert_eq!(fix.edits.len(), 6, "only Aerosmith's own files");
    assert!(fix
        .edits
        .iter()
        .all(|edit| edit.track.id().starts_with("pAerosmith")));
}

#[test]
fn a_guest_track_in_a_flat_folder_leaves_the_album_artist_to_the_editor() {
    let mut files = in_flat_folder("Ann", "Duets", 5, false);
    files[4].credits = vec![credit("a-Bob", "Bob")];
    files.extend(in_flat_folder("Ann", "Solo", 3, true));
    let issues = run(files.clone());
    assert_eq!(only(&issues, IssueKind::MissingAlbumArtist).fix, None);

    // In a folder of its own the album is the folder: every file gets the album artist.
    files.truncate(5);
    let issues = run(files);
    let fix = only(&issues, IssueKind::MissingAlbumArtist)
        .fix
        .as_ref()
        .unwrap();
    assert_eq!(fix.edits.len(), 5);
}

#[test]
fn an_album_folder_whose_numbers_clash_is_reported_without_a_fix() {
    let mut files = in_flat_folder("Queen", "Hits", 3, true);
    files.extend(in_flat_folder("Bowie", "Hits", 2, true));
    let issues = run(files);
    let split = only(&issues, IssueKind::InconsistentAlbumArtist);
    assert_eq!(split.files.len(), 5);
    assert_eq!(split.fix, None);
}

#[test]
fn a_various_artists_album_does_not_take_in_an_artists_own_one() {
    let mut various = in_flat_folder("Various Artists", "Gold", 6, true);
    for (index, file) in various.iter_mut().enumerate() {
        let artist = ["Ann", "Bob"][index % 2];
        file.credits = vec![credit(&format!("a-{artist}"), artist)];
    }
    let own = in_flat_folder("Ann", "Gold", 8, true).split_off(6);
    let issues = run([various, own, in_flat_folder("Ann", "Solo", 2, true)].concat());
    assert!(of_kind(&issues, IssueKind::InconsistentAlbumArtist).is_empty());
}

// ---------------------------------------------------------------------------
// Near-duplicates

#[test]
fn loose_keys_are_a_name_without_its_spelling() {
    assert_eq!(loose("Beatles"), loose("beatles "));
    assert_eq!(loose("Beatles"), loose("Beatles."));
    assert_eq!(loose("R.E.M."), loose("R.E.M"));
    assert_eq!(loose("  The   Beatles  "), loose("beatles"));
    assert_eq!(loose("Beatles, The"), loose("The Beatles"));
    assert_eq!(loose("Punk-Rock"), loose("Punk Rock"));
    assert_eq!(loose("Mr. Mister"), loose("Mr Mister"));
    assert_eq!(loose("Guns N\u{2019} Roses"), loose("Guns N Roses"));
    assert_eq!(
        loose("Blue \u{d6}yster Cult"),
        loose("The Blue Oyster Cult")
    );
    assert_eq!(loose("Drum & Bass"), loose("Drum and Bass"));
    assert_eq!(
        loose("Florence + the Machine"),
        loose("Florence & The Machine")
    );
    // No letters are joined, and a word is never dropped.
    assert_eq!(loose("AC/DC"), loose("AC-DC"));
    assert_ne!(loose("AC/DC"), loose("ACDC"));
    assert_ne!(loose("Hits"), loose("Hits 2"));
    assert_ne!(loose("+44"), loose("44"));
    assert_eq!(loose("The The"), "the", "one word is always left");
    // A name of little but punctuation keeps it.
    assert_eq!(loose("!!!"), "!!!");
    assert_ne!(loose("!!!"), loose("???"));
    assert_ne!(loose("-M-"), loose("M"));
    // Marks that make another letter stay: these are two words, not one.
    assert_ne!(loose("\u{304c}\u{304f}"), loose("\u{304b}\u{304f}"));
}

#[test]
fn near_duplicate_album_artists_are_one_row_per_group_with_the_variants_and_their_files() {
    let mut files = Vec::new();
    for (album, spelling) in [
        ("A", "Beatles"),
        ("B", "Beatles"),
        ("C", "beatles "),
        ("D", "Beatles."),
    ] {
        let mut file = track(album, 1);
        file.album_artist = Some(spelling.to_owned());
        files.push(file);
    }
    // AC/DC and ACDC are different bands to this check.
    for (album, spelling) in [("E", "AC/DC"), ("F", "ACDC")] {
        let mut file = track(album, 1);
        file.album_artist = Some(spelling.to_owned());
        files.push(file);
    }
    let issues = run(files);
    let group = only(&issues, IssueKind::NearDuplicateAlbumArtist);
    assert_eq!(group.subject, "beatles");
    assert_eq!(group.label, "Beatles");
    let values: Vec<(&str, u32)> = group
        .values
        .iter()
        .map(|value| (value.value.as_deref().unwrap(), value.count))
        .collect();
    assert_eq!(values, [("Beatles", 2), ("beatles ", 1), ("Beatles.", 1)]);
    assert_eq!(refs(group), ["pA01", "pB01", "pC01", "pD01"]);
    let fix = group.fix.as_ref().unwrap();
    assert_eq!(fix.kind, FixKind::MostCommonSpelling);
    assert_eq!(fix.value.as_deref(), Some("Beatles"));
    assert_eq!(
        edits(fix),
        vec![
            ("pC01".to_owned(), album_artist("Beatles")),
            ("pD01".to_owned(), album_artist("Beatles")),
        ]
    );
}

#[test]
fn a_tie_between_spellings_has_no_commonest_one() {
    let mut files = Vec::new();
    for (album, spelling) in [("A", "Beatles"), ("B", "beatles")] {
        let mut file = track(album, 1);
        file.album_artist = Some(spelling.to_owned());
        files.push(file);
    }
    assert_eq!(
        only(&run(files), IssueKind::NearDuplicateAlbumArtist).fix,
        None
    );
}

#[test]
fn near_duplicate_album_titles_are_compared_within_one_album_artist() {
    let mut files = Vec::new();
    // Two artists each have a "Greatest Hits": not near-duplicates of each other.
    for (id, artist) in [("A", "Artist One"), ("B", "Artist Two")] {
        let mut file = track(id, 1);
        file.album_title = Some("Greatest Hits".to_owned());
        file.album_artist = Some(artist.to_owned());
        files.push(file);
    }
    assert!(of_kind(&run(files.clone()), IssueKind::NearDuplicateAlbumTitle).is_empty());

    // One artist has it spelled three ways.
    for (id, title) in [
        ("C", "greatest hits"),
        ("D", "Greatest Hits."),
        ("E", "Greatest Hits"),
    ] {
        let mut file = track(id, 1);
        file.album_title = Some(title.to_owned());
        file.album_artist = Some("Artist One".to_owned());
        files.push(file);
    }
    let issues = run(files);
    let group = only(&issues, IssueKind::NearDuplicateAlbumTitle);
    assert_eq!(refs(group), ["pA01", "pC01", "pD01", "pE01"]);
    let fix = group.fix.as_ref().unwrap();
    assert_eq!(fix.value.as_deref(), Some("Greatest Hits"));
    assert_eq!(
        edits(fix),
        vec![
            ("pC01".to_owned(), album_title("Greatest Hits")),
            ("pD01".to_owned(), album_title("Greatest Hits")),
        ]
    );
}

#[test]
fn album_titles_with_no_album_artist_in_a_flat_folder_are_compared_per_artist() {
    let mut files = in_flat_folder("Ann", "Hits", 3, false);
    files.extend(in_flat_folder("Bob", "Hits!", 2, false));
    files.extend(in_flat_folder("Bob", "Other", 2, true));
    assert!(of_kind(&run(files.clone()), IssueKind::NearDuplicateAlbumTitle).is_empty());

    files.extend(in_flat_folder("Ann", "hits", 5, false).split_off(4));
    let issues = run(files);
    let group = only(&issues, IssueKind::NearDuplicateAlbumTitle);
    assert_eq!(group.files.len(), 4, "Ann's files only");
}

#[test]
fn near_duplicate_track_artists_get_a_fix_only_where_each_file_credits_that_one() {
    let mut files = album("One", 4);
    files[0].credits = vec![credit("a-1", "Beatles")];
    files[1].credits = vec![credit("a-1", "Beatles")];
    files[2].credits = vec![credit("a-2", "beatles ")];
    files[3].credits = vec![credit("a-3", "The Beatles")];
    let issues = run(files.clone());
    let group = only(&issues, IssueKind::NearDuplicateArtist);
    assert_eq!(group.subject, "beatles");
    assert_eq!(group.values.len(), 3);
    let fix = group.fix.as_ref().unwrap();
    let change = FixChange {
        artists: Some(Set::Set(vec!["Beatles".to_owned()])),
        ..FixChange::default()
    };
    assert_eq!(
        edits(fix),
        vec![
            ("pOne03".to_owned(), change.clone()),
            ("pOne04".to_owned(), change),
        ]
    );

    // One of the odd ones credits a second artist: its list is for the editor.
    files[3].credits.push(credit("a-4", "Billy Preston"));
    assert_eq!(only(&run(files), IssueKind::NearDuplicateArtist).fix, None);
}

#[test]
fn an_artist_spelled_two_ways_as_the_album_artist_too_is_one_row() {
    // The owner's library: eight albums by the band, one by "The" band.
    let mut files = Vec::new();
    for (title, artist) in [
        ("Spectres", "Blue \u{d6}yster Cult"),
        ("Mirrors", "Blue \u{d6}yster Cult"),
        ("Tyranny", "The Blue \u{d6}yster Cult"),
    ] {
        files.extend(in_flat_folder(artist, title, 3, true));
    }
    let issues = run(files.clone());
    assert_eq!(issues.len(), 1, "{issues:#?}");
    let group = only(&issues, IssueKind::NearDuplicateArtist);
    assert_eq!(group.label, "Blue \u{d6}yster Cult");
    assert_eq!(group.files.len(), 9);
    let fix = group.fix.as_ref().unwrap();
    assert_eq!(fix.edits.len(), 3);
    assert_eq!(
        fix.edits[0].change,
        FixChange {
            artists: Some(Set::Set(vec!["Blue \u{d6}yster Cult".to_owned()])),
            ..album_artist("Blue \u{d6}yster Cult")
        }
    );

    // An album artist to change on a file whose artist is right is a row of its own.
    files[0].album_artist = Some("The Blue \u{d6}yster Cult".to_owned());
    let issues = run(files);
    only(&issues, IssueKind::NearDuplicateArtist);
    only(&issues, IssueKind::NearDuplicateAlbumArtist);
}

#[test]
fn a_genre_spelled_two_ways_is_written_one_way_beside_the_files_other_genres() {
    let genres = |list: &[&str]| -> Vec<String> { list.iter().map(|g| (*g).to_owned()).collect() };
    let mut files = Vec::new();
    for (title, list) in [
        ("A", &["Punk Rock"][..]),
        ("B", &["Punk Rock"]),
        ("C", &["Rock", "Punk-Rock"]),
        ("D", &["punk rock", "Punk Rock", "Punk-Rock"]),
        // Several genres in one value: not a spelling of either.
        ("E", &["Hip-Hop/Rap"]),
        ("F", &["Hip Hop, Rap"]),
    ] {
        let mut file = track(title, 1);
        file.genres = genres(list);
        files.push(file);
    }
    let issues = run(files);
    let group = only(&issues, IssueKind::NearDuplicateGenre);
    assert_eq!(
        (group.subject.as_str(), group.label.as_str()),
        ("punk rock", "Punk Rock")
    );
    assert_eq!(refs(group), ["pA01", "pB01", "pC01", "pD01"]);
    let fix = group.fix.as_ref().unwrap();
    assert_eq!(fix.kind, FixKind::MostCommonSpelling);
    assert_eq!(fix.value.as_deref(), Some("Punk Rock"));
    let set = |list: &[&str]| FixChange {
        genres: Some(Set::Set(genres(list))),
        ..FixChange::default()
    };
    assert_eq!(
        edits(fix),
        vec![
            ("pC01".to_owned(), set(&["Rock", "Punk Rock"])),
            ("pD01".to_owned(), set(&["Punk Rock"])),
        ]
    );
}

// ---------------------------------------------------------------------------
// meta: keys

fn picked(value: &str) -> Vec<(String, bool)> {
    genres::parts(value)
        .unwrap_or_default()
        .into_iter()
        .map(|part| (part.name, part.keep))
        .collect()
}

#[test]
fn a_comma_list_starts_with_its_last_genre_and_joined_ones_with_all() {
    let part = |name: &str, keep: bool| (name.to_owned(), keep);
    assert_eq!(
        picked("Pop, Rock, Metal"),
        [part("Pop", false), part("Rock", false), part("Metal", true)]
    );
    assert_eq!(
        picked("Hard Rock/Heavy Metal"),
        [part("Hard Rock", true), part("Heavy Metal", true)]
    );
    assert_eq!(
        picked("Rock | Blues"),
        [part("Rock", true), part("Blues", true)]
    );
    // Both marks: the last step of the path, all of it.
    assert_eq!(
        picked("Pop, Rock/Metal"),
        [part("Pop", false), part("Rock", true), part("Metal", true)]
    );
    // A genre named twice is one part, picked if either place picks it.
    assert_eq!(
        picked("Rock, Pop, rock"),
        [part("Rock", true), part("Pop", false)]
    );
}

#[test]
fn a_value_that_is_one_genre_has_no_parts() {
    for one in [
        "Rock",
        "R&B",
        "Rock & Roll",
        "Punk-Rock",
        "Singer/Songwriter",
        "Folk, World, & Country",
        "Rock, and Roll",
        "N/A",
        "Top 1,000",
        "Rock,",
        "Rock/rock",
    ] {
        assert_eq!(genres::parts(one), None, "{one}");
    }
}

#[test]
fn values_with_several_genres_are_one_hint_with_a_row_per_genre_list() {
    let mut files = album("One", 4);
    files.extend(album("Two", 3));
    for file in &mut files[..3] {
        file.genres = vec!["Pop, Rock, Metal".to_owned()];
    }
    // The file's other genres are parts of its row, picked as they are.
    files[4].genres = vec!["Live".to_owned(), "Hard Rock/Metal".to_owned()];
    // A file the editor refuses is not in it.
    files[5].track = "mOther".to_owned();
    files[5].genres = vec!["Pop, Rock".to_owned()];
    let issues = run(files);
    let issue = only(&issues, IssueKind::SeveralGenres);
    assert!(issue.kind.is_hint(), "OxiTide reads the list as its genres");
    assert_eq!(
        (issue.subject.as_str(), issue.label.as_str()),
        ("genres", "")
    );
    assert_eq!(refs(issue), ["pOne01", "pOne02", "pOne03", "pTwo01"]);
    assert!(issue.fix.is_none());
    let rows: Vec<_> = issue
        .values
        .iter()
        .map(|value| {
            (
                value.value.as_deref().unwrap(),
                value.count,
                value.parts.len(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [("Pop, Rock, Metal", 3, 3), ("Live; Hard Rock/Metal", 1, 3)]
    );
    assert!(issue.values[1].parts.iter().all(|part| part.keep));
    assert_eq!(issue.art.len(), 2, "a cover of each album");
    assert_eq!(issue.artist, None);
}

#[test]
fn a_title_that_reads_like_a_compilations_is_a_hint_until_the_files_are_marked() {
    for title in [
        "Greatest Hits",
        "The Very Best Of Artist",
        "Artist: Best-Of",
        "Grandes Éxitos",
        "The Hits",
        "The Essential Artist",
        "ザ・ベスト",
    ] {
        assert!(compilations::reads_like_one(title), "{title}");
    }
    for title in [
        "Hits",
        "The Best",
        "Besten",
        "Collected Works",
        "Goldfinger",
    ] {
        assert!(!compilations::reads_like_one(title), "{title}");
    }

    let mut files = album("Greatest Hits", 6);
    files[0].compilation = true;
    let issues = run(files.clone());
    let hint = only(&issues, IssueKind::MaybeCompilation);
    assert!(hint.kind.is_hint());
    assert_eq!(hint.files.len(), 5, "the marked file has nothing to change");
    assert_eq!(hint.artist.as_deref(), Some("Artist"));
    let fix = hint.fix.as_ref().expect("a fix");
    assert_eq!(fix.kind, FixKind::MarkCompilation);
    assert!(edits(fix).iter().all(|(_, change)| *change
        == FixChange {
            compilation: Some(Set::Set(true)),
            ..FixChange::default()
        }));

    for file in &mut files {
        file.compilation = true;
    }
    assert_eq!(run(files), Vec::new());
    // Two tracks of a longer one still say what it is; a single only sounds like one.
    let kinds = |total: u32| -> usize {
        let mut files = album("Best of You", 2);
        for file in &mut files {
            file.track_total = Some(total);
        }
        of_kind(&run(files), IssueKind::MaybeCompilation).len()
    };
    assert_eq!((kinds(16), kinds(2)), (1, 0));
}

#[test]
fn an_issue_about_one_album_names_its_artist_and_a_library_wide_one_does_not() {
    let mut files = album("One", 3);
    files[0].year = None;
    for file in &mut files[1..] {
        file.year = None;
    }
    files.extend(album("Two", 2));
    files[3].genres = vec!["rock".to_owned()];
    files[4].genres = vec!["rock".to_owned()];
    let issues = run(files);
    let year = only(&issues, IssueKind::MissingYear);
    assert_eq!(year.artist.as_deref(), Some("Artist"));
    assert_eq!(
        year.art.iter().map(|art| art.id()).collect::<Vec<_>>(),
        ["artOne"]
    );
    let genre = only(&issues, IssueKind::NearDuplicateGenre);
    assert_eq!(genre.artist, None);
    // The cover on most of its files first.
    assert_eq!(
        genre.art.iter().map(|art| art.id()).collect::<Vec<_>>(),
        ["artOne", "artTwo"]
    );
}

#[test]
fn meta_files_are_reported_and_left_out_of_every_fix_with_their_number() {
    let mut files = album("One", 5);
    files[1].track = "mMetaTwo".to_owned();
    files[3].track = "mMetaFour".to_owned();
    // 2001 on three files, 1999 on two: one of the odd ones is a meta file, one is not.
    files[3].year = Some(1999);
    files[4].year = Some(1999);
    let issues = run(files.clone());
    let unreliable = only(&issues, IssueKind::NotReliable);
    assert_eq!(refs(unreliable), ["mMetaTwo", "mMetaFour"]);
    assert_eq!(unreliable.fix, None);
    let fix = only(&issues, IssueKind::InconsistentYear)
        .fix
        .as_ref()
        .unwrap();
    assert_eq!(edits(fix), vec![("pOne05".to_owned(), set_year("2001"))]);
    assert_eq!(fix.skipped_meta, 1, "the meta file is left out and counted");

    // Both odd ones out are meta files: nothing is left to write.
    files[4].track = "mMetaFive".to_owned();
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::InconsistentYear).fix, None);
}

#[test]
fn a_fix_whose_files_are_all_meta_is_no_fix() {
    let mut files = album("One", 3);
    files[0].track = "mOnly".to_owned();
    files[0].year = Some(1999);
    let issues = run(files);
    assert_eq!(only(&issues, IssueKind::InconsistentYear).fix, None);
}

// ---------------------------------------------------------------------------
// Order, wire shape

#[test]
fn issues_are_listed_by_kind_then_label() {
    let mut a = album("Zed", 2);
    let mut b = album("alpha", 2);
    a[0].title = None;
    b[0].title = None;
    b[1].artist = None;
    let issues = run([a, b].concat());
    let listed: Vec<(IssueKind, &str)> = issues
        .iter()
        .map(|issue| (issue.kind, issue.label.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            (IssueKind::MissingTitle, "alpha"),
            (IssueKind::MissingTitle, "Zed"),
            (IssueKind::MissingArtist, "alpha"),
        ]
    );
}

#[test]
fn the_kinds_are_listed_in_order_and_have_distinct_names() {
    let mut all = IssueKind::ALL.to_vec();
    all.sort();
    assert_eq!(all, IssueKind::ALL, "ALL is in listing order");
    let mut names: Vec<&str> = IssueKind::ALL.iter().map(|kind| kind.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), IssueKind::ALL.len());
}

#[test]
fn file_names_sort_the_way_a_person_reads_them() {
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(natural("2 - b.flac", "10 - a.flac"), Less);
    assert_eq!(natural("02 b", "2 b"), Equal);
    assert_eq!(natural("Track 9", "track 10"), Less);
    assert_eq!(natural("b", "A"), Greater);
    assert_eq!(natural("a", "a1"), Less);
}

// ---------------------------------------------------------------------------
// Over a real index

mod index {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use oxitide_core::AudioFormat;

    use super::*;
    use crate::audio_key::AudioKey;
    use crate::index::{ArtOrigin, Index, KeyedLocation, LocationArt, LocationKey, NewLocation};
    use crate::tags::{art_ref, FileTags};
    use crate::volume::{LibraryRoot, VolumeId};

    fn open(name: &str) -> (Index, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("oxitide-health-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Index::open(dir.join("local.db")).unwrap().index, dir)
    }

    fn root() -> LibraryRoot {
        LibraryRoot {
            volume: VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-0000000000a1"),
            path_in_volume: "Music".to_owned(),
            label: None,
        }
    }

    fn tags(title: &str, artist: &str, album: &str, number: u32) -> FileTags {
        FileTags {
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            artists: vec![artist.to_owned()],
            album: Some(album.to_owned()),
            album_artist: Some(artist.to_owned()),
            track_number: Some(number),
            track_total: Some(10),
            disc_number: Some(1),
            year: Some(2001),
            genres: vec!["Rock".to_owned()],
            format: AudioFormat::default(),
            duration: Duration::from_secs(200),
            ..FileTags::default()
        }
    }

    fn put(index: &Index, relative: &str, key: AudioKey, tags: FileTags, art: Option<ArtOrigin>) {
        let location = LocationKey {
            root: root(),
            relative_path: relative.to_owned(),
        };
        index
            .add_location(NewLocation {
                location: location.clone(),
                size: 10,
                mtime: 1,
                tags: tags.clone(),
                art: art.map(|origin| LocationArt {
                    art: art_ref(b"cover"),
                    origin,
                    size: 10,
                }),
            })
            .unwrap();
        index
            .attach_audio_key(KeyedLocation {
                location,
                key,
                tags,
            })
            .unwrap();
    }

    #[test]
    fn the_pass_reads_primary_copies_credits_art_and_meta_keys_from_the_index() {
        let (index, dir) = open("pass");
        let embedded = Some(ArtOrigin::Embedded);
        // A clean album of two tracks, one with an embedded cover and one without.
        put(
            &index,
            "A/One/01.flac",
            AudioKey::Packets(1),
            tags("a", "Ann", "One", 1),
            embedded,
        );
        put(
            &index,
            "A/One/02.flac",
            AudioKey::Packets(2),
            tags("b", "Ann", "One", 2),
            None,
        );
        // A `meta:` file.
        put(
            &index,
            "B/Two/01.flac",
            AudioKey::Meta(3),
            tags("c", "Bob", "Two", 1),
            embedded,
        );
        // A track kept in two files: the first by path is primary, the second is not
        // looked at, so its missing title is not reported.
        put(
            &index,
            "C/Three/01.flac",
            AudioKey::Packets(4),
            tags("d", "Cy", "Three", 1),
            embedded,
        );
        let mut other = tags("d", "Cy", "Three", 1);
        other.title = None;
        put(
            &index,
            "C/Three/copy.flac",
            AudioKey::Packets(4),
            other,
            embedded,
        );

        let report = check(&index, Options::default()).unwrap();
        assert_eq!(report.tracks, 4);
        let by_kind: Vec<IssueKind> = report.issues.iter().map(|issue| issue.kind).collect();
        assert_eq!(
            by_kind,
            [IssueKind::MissingCover, IssueKind::NotReliable],
            "{:#?}",
            report.issues
        );
        let cover = &report.issues[0];
        assert_eq!(cover.files.len(), 1);
        assert_eq!(cover.label, "One");
        assert!(cover.album.is_some());
        assert_eq!(cover.fix, None, "no folder image: nothing to embed");
        let meta = &report.issues[1];
        assert_eq!(meta.files[0].id(), AudioKey::Meta(3).id());
        drop(index);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_tags_of_some_tracks_are_read_from_the_index_in_the_order_asked() {
        let (index, path) = open("tags-of");
        put(
            &index,
            "A/01.flac",
            AudioKey::Packets(1),
            FileTags {
                genres: vec!["Rock".to_owned(), "Pop".to_owned()],
                ..tags("First", "Artist One", "Album", 1)
            },
            Some(ArtOrigin::Folder),
        );
        put(
            &index,
            "A/02.flac",
            AudioKey::Packets(2),
            tags("Second", "Artist Two", "Album", 2),
            None,
        );
        let all = super::super::check(&index, Options::default()).unwrap();
        assert_eq!(all.tracks, 2);
        let of = |key: AudioKey| TrackRef::new(LOCAL_SOURCE_KEY, &key.id()).unwrap();
        let wanted = [
            of(AudioKey::Packets(2)),
            TrackRef::tidal(9),
            of(AudioKey::Packets(77)),
            of(AudioKey::Packets(1)),
        ];
        let found = tags_of(&index, &wanted).unwrap();
        let titles: Vec<_> = found.iter().map(|file| file.title.as_deref()).collect();
        assert_eq!(titles, [Some("Second"), Some("First")]);
        let first = &found[1];
        assert_eq!(first.file_name, "01.flac");
        assert_eq!(first.artists, ["Artist One"]);
        assert_eq!(first.genres, ["Rock", "Pop"]);
        assert_eq!(first.cover, CoverNow::Folder);
        assert!(first.art.is_some() && first.album_ref.is_some() && !first.compilation);
        assert_eq!(found[0].cover, CoverNow::None);
        drop(index);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_folder_image_is_a_missing_cover_with_a_fix_and_credits_count_for_the_album_artist() {
        let (index, dir) = open("folder");
        let folder = Some(ArtOrigin::Folder);
        for (n, artist) in [(1_u128, "Ann"), (2, "Ann"), (3, "Bob")] {
            let mut file = tags(&format!("t{n}"), artist, "Mix", n as u32);
            file.album_artist = None;
            put(
                &index,
                &format!("Mix/{n:02}.flac"),
                AudioKey::Packets(n),
                file,
                folder,
            );
        }
        let report = check(&index, Options::default()).unwrap();
        let cover = report
            .issues
            .iter()
            .find(|issue| issue.kind == IssueKind::MissingCover)
            .unwrap();
        assert_eq!(cover.fix.as_ref().unwrap().edits.len(), 3);
        let missing = report
            .issues
            .iter()
            .find(|issue| issue.kind == IssueKind::MissingAlbumArtist)
            .expect("two artists, no album artist");
        let fix = missing.fix.as_ref().unwrap();
        assert_eq!(fix.value.as_deref(), Some("Ann"), "Ann is on 2 of 3 tracks");
        assert_eq!(fix.edits.len(), 3);
        drop(index);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The timing of the pass over 20,000 tracks (2,000 albums of ten, one in seven with
    /// a duplicated number, one in eleven with a stray year). Debug builds are slow and
    /// a wall-clock assertion would be flaky, so this is a measurement:
    /// `cargo test -p oxitide-local --release health::tests::index::twenty_thousand -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: run with --release -- --ignored --nocapture"]
    fn twenty_thousand_tracks_one_pass() {
        let (index, dir) = open("twenty-thousand");
        let embedded = Some(ArtOrigin::Embedded);
        let started = Instant::now();
        let mut batch: Vec<(String, AudioKey, FileTags)> = Vec::new();
        let flush = |batch: &mut Vec<(String, AudioKey, FileTags)>| {
            let mut new = Vec::new();
            let mut keyed = Vec::new();
            for (relative, key, tags) in batch.drain(..) {
                let location = LocationKey {
                    root: root(),
                    relative_path: relative,
                };
                new.push(NewLocation {
                    location: location.clone(),
                    size: 10,
                    mtime: 1,
                    tags: tags.clone(),
                    art: Some(LocationArt {
                        art: art_ref(b"cover"),
                        origin: ArtOrigin::Embedded,
                        size: 10,
                    }),
                });
                keyed.push(KeyedLocation {
                    location,
                    key,
                    tags,
                });
            }
            index.add_locations(new).unwrap();
            index.attach_audio_keys(keyed).unwrap();
        };
        let _ = embedded;
        for n in 0..20_000_u32 {
            let album = n / 10;
            let artist = format!("Artist {:03}", album / 10);
            let name = format!("Album {album:04}");
            let mut file = tags(&format!("Song {n:05}"), &artist, &name, n % 10 + 1);
            if album % 7 == 0 && n % 10 == 5 {
                file.track_number = Some(4);
            }
            if album % 11 == 0 && n % 10 == 2 {
                file.year = Some(1990);
            }
            batch.push((
                format!("{artist}/{name}/{:02} Song {n:05}.flac", n % 10 + 1),
                AudioKey::Packets(u128::from(n) + 1),
                file,
            ));
            if batch.len() == 500 {
                flush(&mut batch);
            }
        }
        flush(&mut batch);
        println!("built 20,000 tracks in {:?}", started.elapsed());

        let started = Instant::now();
        let report = check(&index, Options::default()).unwrap();
        let took = started.elapsed();
        println!(
            "health pass over {} tracks: {:?}, {} issues",
            report.tracks,
            took,
            report.issues.len()
        );
        assert_eq!(report.tracks, 20_000);
        assert!(!report.issues.is_empty());
        drop(index);
        let _ = std::fs::remove_dir_all(dir);
    }
}
