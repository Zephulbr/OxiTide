//! The mix read and the added time behind it, on a temp index (no audio file: the write
//! path takes the tags the scanner would hand it).

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::audio_key::AudioKey;
use crate::index::{KeyedLocation, LocationKey, NewLocation, WrittenLocation};
use crate::tags::FileTags;
use crate::volume::{LibraryRoot, VolumeId};

const VOLUME: &str = "linux-uuid:00000000-0000-0000-0000-0000000000a1";

fn open(name: &str) -> (Index, PathBuf) {
    let dir = std::env::temp_dir().join(format!("oxitide-mixes-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let index = Index::open(dir.join("local.db")).unwrap().index;
    (index, dir)
}

fn root(path: &str) -> LibraryRoot {
    LibraryRoot {
        volume: VolumeId::from_stored(VOLUME),
        path_in_volume: path.to_owned(),
        label: None,
    }
}

fn key(root: &LibraryRoot, relative: &str) -> LocationKey {
    LocationKey {
        root: root.clone(),
        relative_path: relative.to_owned(),
    }
}

fn tags(title: &str, artist: &str, genres: &[&str], year: Option<u32>) -> FileTags {
    FileTags {
        title: Some(title.to_owned()),
        artist: Some(artist.to_owned()),
        artists: vec![artist.to_owned()],
        album: Some("Album".to_owned()),
        album_artist: Some(artist.to_owned()),
        genres: genres.iter().map(|genre| (*genre).to_owned()).collect(),
        year,
        duration: Duration::from_secs(200),
        ..FileTags::default()
    }
}

fn add(index: &Index, root: &LibraryRoot, relative: &str, file_tags: FileTags, mtime: i64) {
    index
        .add_location(NewLocation {
            location: key(root, relative),
            size: 100,
            mtime,
            tags: file_tags,
            art: None,
        })
        .unwrap();
}

fn attach(index: &Index, root: &LibraryRoot, relative: &str, audio: u128, file_tags: FileTags) {
    index
        .attach_audio_key(KeyedLocation {
            location: key(root, relative),
            key: AudioKey::Packets(audio),
            tags: file_tags,
        })
        .unwrap();
}

/// The added time of the only track, as the shelves read it.
fn added_of_only_track(index: &Index) -> i64 {
    let tracks = read(index).unwrap();
    assert_eq!(tracks.len(), 1, "one track");
    tracks[0].added_at
}

#[test]
fn the_read_returns_one_row_per_track_with_what_the_shelves_group_by() {
    let (index, dir) = open("rows");
    let r = root("Music");
    let one = tags("One", "Ann", &["Rock", "Indie"], Some(1994));
    add(&index, &r, "a/one.flac", one.clone(), 5_000_000_000);
    attach(&index, &r, "a/one.flac", 1, one);
    let two = tags("Two", "Bob", &[], None);
    add(&index, &r, "a/two.flac", two.clone(), 6_000_000_000);
    attach(&index, &r, "a/two.flac", 2, two);
    // Still indexing (no audio key): not a track yet, so not in the read.
    add(
        &index,
        &r,
        "a/three.flac",
        tags("Three", "Cy", &[], None),
        7,
    );

    let rows = read(&index).unwrap();
    assert_eq!(rows.len(), 2);
    let first = &rows[0];
    assert_eq!(first.genres, ["Rock", "Indie"]);
    assert_eq!(first.year, Some(1994));
    assert!(first.album.is_some());
    assert_eq!(first.artists.len(), 1);
    assert_eq!(first.artists[0].name, "Ann");
    assert_eq!(rows[1].genres, Vec::<String>::new());
    assert_eq!(rows[1].year, None);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_row_with_no_added_time_reads_as_its_modification_time_in_seconds() {
    let (index, dir) = open("fallback");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);
    // mtime is nanoseconds: 1,700,000,000 s.
    add(&index, &r, "one.flac", t.clone(), 1_700_000_000_000_000_000);
    attach(&index, &r, "one.flac", 1, t);
    assert_eq!(added_of_only_track(&index), 1_700_000_000);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn note_added_sets_the_time_once_and_a_second_call_never_moves_it() {
    let (index, dir) = open("once");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);
    add(&index, &r, "one.flac", t.clone(), 9_000_000_000_000_000_000);
    attach(&index, &r, "one.flac", 1, t);

    assert_eq!(
        index
            .note_added(vec![(key(&r, "one.flac"), 1_000)])
            .unwrap(),
        1
    );
    assert_eq!(added_of_only_track(&index), 1_000);
    // A later scan offers a later time (or an earlier one): neither is taken.
    assert_eq!(
        index
            .note_added(vec![(key(&r, "one.flac"), 5_000)])
            .unwrap(),
        0
    );
    assert_eq!(
        index.note_added(vec![(key(&r, "one.flac"), 10)]).unwrap(),
        0
    );
    assert_eq!(added_of_only_track(&index), 1_000);
    // A location that is not indexed is skipped, not an error.
    assert_eq!(
        index.note_added(vec![(key(&r, "none.flac"), 1)]).unwrap(),
        0
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_tag_write_and_a_rewritten_row_keep_the_added_time() {
    let (index, dir) = open("tagwrite");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);
    add(&index, &r, "one.flac", t.clone(), 1_000_000_000);
    attach(&index, &r, "one.flac", 1, t);
    index
        .note_added(vec![(key(&r, "one.flac"), 1_000)])
        .unwrap();

    // The editor rewrote the file: new size, new modification time, new tags.
    index
        .update_written_location(
            &key(&r, "one.flac"),
            WrittenLocation {
                size: 9_999,
                mtime: 8_000_000_000_000_000_000,
                tags: tags("One (fixed)", "Ann", &["Jazz"], Some(2001)),
                art: None,
            },
        )
        .unwrap();
    // A scan that sees the changed file upserts the same row again.
    add(
        &index,
        &r,
        "one.flac",
        tags("One (fixed)", "Ann", &["Jazz"], Some(2001)),
        8_100_000_000_000_000_000,
    );
    assert_eq!(added_of_only_track(&index), 1_000);
    assert_eq!(read(&index).unwrap()[0].genres, ["Jazz"]);
    let _ = fs::remove_dir_all(dir);
}

/// The hard order of a scan that finds a moved non-FLAC file: the old path is removed
/// (and its track with it) before the new path is keyed, and the new file's creation time
/// is later. The track keeps the earliest time.
#[test]
fn a_moved_file_keeps_its_earliest_added_time_even_after_the_old_track_was_pruned() {
    let (index, dir) = open("moved");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);

    add(&index, &r, "old/one.mp3", t.clone(), 1);
    index
        .note_added(vec![(key(&r, "old/one.mp3"), 1_000)])
        .unwrap();
    attach(&index, &r, "old/one.mp3", 7, t.clone());
    assert_eq!(added_of_only_track(&index), 1_000);

    // The scan: the new path is indexed (added later), the old path is removed and its
    // track pruned, and only then is the new path keyed.
    add(&index, &r, "new/one.mp3", t.clone(), 2);
    index
        .note_added(vec![(key(&r, "new/one.mp3"), 5_000)])
        .unwrap();
    assert!(index.remove_location(key(&r, "old/one.mp3")).unwrap());
    assert!(
        read(&index).unwrap().is_empty(),
        "the track went with its last file"
    );
    attach(&index, &r, "new/one.mp3", 7, t);

    assert_eq!(added_of_only_track(&index), 1_000, "the earliest survives");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_copy_of_the_same_audio_added_later_does_not_move_the_track() {
    let (index, dir) = open("copy");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);
    for (relative, at) in [("a/one.flac", 3_000), ("b/one.flac", 2_000)] {
        add(&index, &r, relative, t.clone(), 1);
        index.note_added(vec![(key(&r, relative), at)]).unwrap();
        attach(&index, &r, relative, 9, t.clone());
    }
    assert_eq!(added_of_only_track(&index), 2_000);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn forgetting_missing_tracks_forgets_their_added_time_but_the_scan_does_not() {
    let (index, dir) = open("forget");
    let r = root("Music");
    let t = tags("One", "Ann", &[], None);
    add(&index, &r, "one.flac", t.clone(), 1);
    index
        .note_added(vec![(key(&r, "one.flac"), 1_000)])
        .unwrap();
    attach(&index, &r, "one.flac", 5, t.clone());
    add(&index, &r, "two.flac", t.clone(), 1);
    index
        .note_added(vec![(key(&r, "two.flac"), 2_000)])
        .unwrap();
    attach(&index, &r, "two.flac", 6, t);

    let stored = |index: &Index| -> i64 {
        let connection = open_reader(index.path()).unwrap();
        connection
            .query_row("SELECT count(*) FROM track_added", [], |row| row.get(0))
            .unwrap()
    };
    // A scan's removal leaves the time (a moved file is keyed again afterwards).
    index.remove_location(key(&r, "one.flac")).unwrap();
    assert_eq!(stored(&index), 2);

    // "Forget missing" is the user saying the file is gone: the unavailable track's time
    // goes with it.
    index
        .set_location_available(&key(&r, "two.flac"), false)
        .unwrap();
    index.forget_missing().unwrap();
    assert_eq!(
        stored(&index),
        1,
        "only the scan-pruned track's time is left"
    );
    let _ = fs::remove_dir_all(dir);
}
