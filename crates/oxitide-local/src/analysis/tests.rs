//! The analysis reads and writes on a temp index (no audio file: the write path takes the
//! tags the scanner would hand it).

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::audio_key::AudioKey;
use crate::index::{KeyedLocation, LocationKey, NewLocation};
use crate::tags::FileTags;
use crate::volume::{VolumeError, VolumeInfo, VolumeKind, VolumeLocation};

const DISK: &str = "linux-uuid:00000000-0000-0000-0000-0000000000b1";
const USB: &str = "linux-uuid:00000000-0000-0000-0000-0000000000b2";
const V: u32 = 3;

fn open(name: &str) -> (Index, PathBuf) {
    let dir = std::env::temp_dir().join(format!("oxitide-analysis-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let index = Index::open(dir.join("local.db")).unwrap().index;
    (index, dir)
}

fn root(volume: &str) -> LibraryRoot {
    LibraryRoot {
        volume: VolumeId::from_stored(volume),
        path_in_volume: "Music".to_owned(),
        label: None,
    }
}

fn key(root: &LibraryRoot, relative: &str) -> LocationKey {
    LocationKey {
        root: root.clone(),
        relative_path: relative.to_owned(),
    }
}

fn tags() -> FileTags {
    FileTags {
        title: Some("Song".to_owned()),
        duration: Duration::from_secs(200),
        ..FileTags::default()
    }
}

/// Indexes one file as track `audio` and returns its id. `mtime` is in nanoseconds; with
/// no added time of its own the file's modification time orders it.
fn track(index: &Index, root: &LibraryRoot, relative: &str, audio: u128, mtime: i64) -> String {
    file(index, root, relative, 100, mtime);
    index
        .attach_audio_key(KeyedLocation {
            location: key(root, relative),
            key: AudioKey::Packets(audio),
            tags: tags(),
        })
        .unwrap();
    AudioKey::Packets(audio).track_ref().id().to_owned()
}

/// Adds or updates the file's row (a rescan that saw a new size or time keeps its track).
fn file(index: &Index, root: &LibraryRoot, relative: &str, size: u64, mtime: i64) {
    index
        .add_location(NewLocation {
            location: key(root, relative),
            size,
            mtime,
            tags: tags(),
            art: None,
        })
        .unwrap();
}

const SECOND: i64 = 1_000_000_000;

fn pick<'a>(first: &'a [String], skip: &'a [VolumeId]) -> Pick<'a> {
    Pick {
        version: V,
        first,
        skip_volumes: skip,
        skip_tracks: &[],
        limit: 10,
    }
}

fn ids(candidates: &[Candidate]) -> Vec<&str> {
    candidates
        .iter()
        .map(|candidate| candidate.track.as_str())
        .collect()
}

fn failure(track: &str, version: u32, size: u64, mtime: i64) -> Failure {
    Failure {
        track: track.to_owned(),
        version,
        reason: FailureReason::TooShort,
        size,
        mtime,
    }
}

#[test]
fn the_upcoming_tracks_come_first_then_the_newest_then_the_rest_by_id() {
    let (index, _dir) = open("order");
    let disk = root(DISK);
    let old = track(&index, &disk, "old.flac", 1, 10 * SECOND);
    let new = track(&index, &disk, "new.flac", 2, 30 * SECOND);
    let mid = track(&index, &disk, "mid.flac", 3, 20 * SECOND);
    let added = index
        .note_added(vec![
            (key(&disk, "old.flac"), 40),
            (key(&disk, "mid.flac"), 25),
        ])
        .unwrap();
    assert_eq!(added, 2);

    // `old` was added last (40 s), then `new` (its file time, 30 s), then `mid` (25 s).
    let found = candidates(&index, &pick(&[], &[])).unwrap();
    assert_eq!(ids(&found), [old.as_str(), new.as_str(), mid.as_str()]);

    // The upcoming queue goes first, in its own order, and is not listed twice.
    let first = vec![mid.clone(), "unknown".to_owned(), new.clone()];
    let found = candidates(&index, &pick(&first, &[])).unwrap();
    assert_eq!(ids(&found), [mid.as_str(), new.as_str(), old.as_str()]);

    // The limit counts the upcoming ones too.
    let found = candidates(
        &index,
        &Pick {
            limit: 1,
            ..pick(&first, &[])
        },
    )
    .unwrap();
    assert_eq!(ids(&found), [mid.as_str()]);

    // The candidate carries the file to open.
    assert_eq!(found[0].relative_path, "mid.flac");
    assert_eq!(found[0].root.volume.as_str(), DISK);
    assert_eq!(found[0].size, 100);
    assert_eq!(found[0].mtime, 20 * SECOND);
}

#[test]
fn a_skipped_volume_and_a_drive_that_is_away_leave_their_tracks_for_later() {
    let (index, _dir) = open("skip");
    let disk = root(DISK);
    let usb = root(USB);
    let on_disk = track(&index, &disk, "a.flac", 1, SECOND);
    let on_usb = track(&index, &usb, "b.flac", 2, 2 * SECOND);

    let skip = vec![VolumeId::from_stored(DISK)];
    let first = vec![on_disk.clone()];
    let found = candidates(&index, &pick(&first, &skip)).unwrap();
    assert_eq!(
        ids(&found),
        [on_usb.as_str()],
        "the skipped drive's upcoming track waits"
    );

    // A deferred track waits too, even when it is next in the queue.
    let deferred = vec![on_usb.clone()];
    let found = candidates(
        &index,
        &Pick {
            skip_tracks: &deferred,
            ..pick(&deferred, &skip)
        },
    )
    .unwrap();
    assert!(found.is_empty(), "{found:?}");

    index.set_root_available(&usb, false).unwrap();
    let found = candidates(&index, &pick(&[], &[])).unwrap();
    assert_eq!(
        ids(&found),
        [on_disk.as_str()],
        "an unavailable file is not tried"
    );
}

#[test]
fn a_stored_analysis_of_this_version_is_done_and_another_version_is_analysed_again() {
    let (index, _dir) = open("versions");
    let disk = root(DISK);
    let one = track(&index, &disk, "one.flac", 1, SECOND);
    let two = track(&index, &disk, "two.flac", 2, 2 * SECOND);

    assert!(index
        .store_analysis(&one, V, "{\"a\":1}".to_owned())
        .unwrap());
    assert!(index
        .store_analysis(&two, V - 1, "{\"old\":1}".to_owned())
        .unwrap());
    let found = candidates(&index, &pick(&[], &[])).unwrap();
    assert_eq!(ids(&found), [two.as_str()], "only the old version is due");

    // The loader reads only this version's rows.
    let rows = stored(&index, V, &[one.clone(), two.clone()]).unwrap();
    assert_eq!(
        rows,
        [StoredRow {
            track: one.clone(),
            features: "{\"a\":1}".to_owned()
        }]
    );
    assert!(stored(&index, V, &[]).unwrap().is_empty());

    // A re-analysis replaces the row.
    assert!(index
        .store_analysis(&two, V, "{\"new\":1}".to_owned())
        .unwrap());
    assert!(candidates(&index, &pick(&[], &[])).unwrap().is_empty());
    let rows = stored(&index, V, std::slice::from_ref(&two)).unwrap();
    assert_eq!(rows[0].features, "{\"new\":1}");

    // A version bump makes every track due again.
    let bumped = Pick {
        version: V + 1,
        ..pick(&[], &[])
    };
    assert_eq!(candidates(&index, &bumped).unwrap().len(), 2);
}

#[test]
fn the_bulk_read_visits_every_row_of_this_version_in_track_order() {
    let (index, _dir) = open("bulk");
    let disk = root(DISK);
    let mut made: Vec<String> = (1..=5)
        .map(|n| track(&index, &disk, &format!("{n}.flac"), n, SECOND))
        .collect();
    let json = |id: &str| format!("{{\"id\":\"{id}\"}}");
    for (n, id) in made.iter().enumerate() {
        let version = if n == 2 { V - 1 } else { V };
        assert!(index.store_analysis(id, version, json(id)).unwrap());
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    let visited = for_each_stored(&index, V, |track, features| {
        seen.push((track.to_owned(), features.to_owned()));
    })
    .unwrap();
    assert_eq!(visited, 4, "the row of another version is left out");
    made.remove(2);
    made.sort();
    let expected: Vec<(String, String)> = made.iter().map(|id| (id.clone(), json(id))).collect();
    assert_eq!(seen, expected);

    // An empty index visits nothing.
    let (empty, _dir) = open("bulk-empty");
    assert_eq!(
        for_each_stored(&empty, V, |_, _| panic!("no row")).unwrap(),
        0
    );
}

#[test]
fn a_failure_is_not_retried_until_its_file_changes_or_the_version_moves_on() {
    let (index, _dir) = open("failures");
    let disk = root(DISK);
    let short = track(&index, &disk, "short.flac", 1, SECOND);

    assert!(index
        .record_analysis_failure(failure(&short, V, 100, SECOND))
        .unwrap());
    assert!(
        candidates(&index, &pick(&[], &[])).unwrap().is_empty(),
        "the same file is not tried again"
    );
    assert!(
        candidates(&index, &pick(std::slice::from_ref(&short), &[]))
            .unwrap()
            .is_empty(),
        "not even when it is next in the queue"
    );
    let bumped = Pick {
        version: V + 1,
        ..pick(&[], &[])
    };
    assert_eq!(
        candidates(&index, &bumped).unwrap().len(),
        1,
        "a new version retries"
    );

    // The file changed (a rescan saw a new size): it is tried again.
    file(&index, &disk, "short.flac", 120, SECOND);
    let found = candidates(&index, &pick(&[], &[])).unwrap();
    assert_eq!(ids(&found), [short.as_str()]);
    assert_eq!(found[0].size, 120);
    // So is a new modification time.
    index
        .record_analysis_failure(failure(&short, V, 120, SECOND))
        .unwrap();
    assert!(candidates(&index, &pick(&[], &[])).unwrap().is_empty());
    file(&index, &disk, "short.flac", 120, 2 * SECOND);
    assert_eq!(candidates(&index, &pick(&[], &[])).unwrap().len(), 1);

    // A result clears the failure.
    index
        .record_analysis_failure(failure(&short, V, 120, 2 * SECOND))
        .unwrap();
    assert_eq!(counts(&index, V).unwrap().failed, 1);
    assert!(index.store_analysis(&short, V, "{}".to_owned()).unwrap());
    let after = counts(&index, V).unwrap();
    assert_eq!((after.analysed, after.failed), (1, 0));
}

#[test]
fn the_counts_say_analysed_and_failed_of_the_tracks_at_this_version() {
    let (index, _dir) = open("counts");
    let disk = root(DISK);
    let a = track(&index, &disk, "a.flac", 1, SECOND);
    let b = track(&index, &disk, "b.flac", 2, SECOND);
    let c = track(&index, &disk, "c.flac", 3, SECOND);
    let _d = track(&index, &disk, "d.flac", 4, SECOND);
    // Still indexing: not a track.
    file(&index, &disk, "e.flac", 100, SECOND);

    index.store_analysis(&a, V, "{}".to_owned()).unwrap();
    index.store_analysis(&b, V - 1, "{}".to_owned()).unwrap();
    index
        .record_analysis_failure(failure(&c, V, 100, SECOND))
        .unwrap();
    // An old version's failure is not this version's.
    index
        .record_analysis_failure(failure(&b, V - 1, 100, SECOND))
        .unwrap();
    assert_eq!(
        counts(&index, V).unwrap(),
        AnalysisCounts {
            total: 4,
            analysed: 1,
            failed: 1
        }
    );
}

#[test]
fn a_track_that_leaves_the_index_takes_its_analysis_and_failure_with_it() {
    let (index, _dir) = open("cascade");
    let disk = root(DISK);
    let usb = root(USB);
    let one = track(&index, &disk, "one.flac", 1, SECOND);
    let two = track(&index, &usb, "two.flac", 2, SECOND);
    index.store_analysis(&one, V, "{}".to_owned()).unwrap();
    index
        .record_analysis_failure(failure(&one, V, 1, 1))
        .unwrap();
    index.store_analysis(&two, V, "{}".to_owned()).unwrap();
    index
        .record_analysis_failure(failure(&two, V, 1, 1))
        .unwrap();
    // `store` cleared the failures; record them again after it, as a re-analysis would.
    index
        .record_analysis_failure(failure(&one, V, 1, 1))
        .unwrap();
    index
        .record_analysis_failure(failure(&two, V, 1, 1))
        .unwrap();

    // A removed file (its last location) drops the track's rows.
    assert!(index.remove_location(key(&disk, "one.flac")).unwrap());
    assert!(stored(&index, V, std::slice::from_ref(&one))
        .unwrap()
        .is_empty());
    // "Forget missing" drops them through the cascade.
    index.set_root_available(&usb, false).unwrap();
    index.forget_missing().unwrap();
    assert!(stored(&index, V, std::slice::from_ref(&two))
        .unwrap()
        .is_empty());

    let connection = rusqlite::Connection::open(index.path()).unwrap();
    let left: i64 = connection
        .query_row(
            "SELECT (SELECT count(*) FROM analysis) + (SELECT count(*) FROM analysis_failures)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0, "no analysis row outlives its track");

    // A result or a failure for a track that is gone writes nothing.
    assert!(!index.store_analysis(&one, V, "{}".to_owned()).unwrap());
    assert!(!index
        .record_analysis_failure(failure(&one, V, 1, 1))
        .unwrap());
}

#[test]
fn the_due_tracks_are_counted_per_drive_whether_or_not_it_is_there() {
    let (index, _dir) = open("due");
    let disk = root(DISK);
    let usb = root(USB);
    let done = track(&index, &usb, "done.flac", 1, SECOND);
    let failed = track(&index, &usb, "failed.flac", 2, SECOND);
    let _due = track(&index, &usb, "due.flac", 3, SECOND);
    let old = track(&index, &usb, "old.flac", 4, SECOND);
    let _here = track(&index, &disk, "here.flac", 5, SECOND);
    index.store_analysis(&done, V, "{}".to_owned()).unwrap();
    index.store_analysis(&old, V - 1, "{}".to_owned()).unwrap();
    index
        .record_analysis_failure(failure(&failed, V, 100, SECOND))
        .unwrap();

    let expected = vec![
        (VolumeId::from_stored(DISK), 1),
        (VolumeId::from_stored(USB), 2),
    ];
    let mut counted = due_by_volume(&index, V).unwrap();
    counted.sort();
    assert_eq!(counted, expected, "analysed and failed tracks are not due");

    // The scan host marked the drive's files unavailable: they still wait for it.
    index.set_root_available(&usb, false).unwrap();
    let mut counted = due_by_volume(&index, V).unwrap();
    counted.sort();
    assert_eq!(counted, expected);

    // The failed file changed, so it is due again.
    file(&index, &usb, "failed.flac", 120, SECOND);
    let counted = due_by_volume(&index, V).unwrap();
    assert!(
        counted.contains(&(VolumeId::from_stored(USB), 3)),
        "{counted:?}"
    );
}

#[test]
fn a_track_whose_file_is_gone_from_a_connected_drive_is_missing_until_a_rescan() {
    let (index, _dir) = open("missing");
    let disk = root(DISK);
    let usb = root(USB);
    let gone = track(&index, &disk, "gone.flac", 1, SECOND);
    let done = track(&index, &disk, "done.flac", 2, SECOND);
    let failed = track(&index, &disk, "failed.flac", 3, SECOND);
    let _due = track(&index, &disk, "due.flac", 4, SECOND);
    let _away = track(&index, &usb, "away.flac", 5, SECOND);
    let none: &[VolumeId] = &[];
    assert_eq!(missing(&index, V, none).unwrap(), 0, "every file is there");

    // Playback or the job found the file gone: its location is unavailable.
    assert!(index
        .set_location_available(&key(&disk, "gone.flac"), false)
        .unwrap());
    assert_eq!(missing(&index, V, none).unwrap(), 1);
    // Analysed and failed tracks are counted there, never here.
    for relative in ["done.flac", "failed.flac"] {
        index
            .set_location_available(&key(&disk, relative), false)
            .unwrap();
    }
    index.store_analysis(&done, V, "{}".to_owned()).unwrap();
    index
        .record_analysis_failure(failure(&failed, V, 100, SECOND))
        .unwrap();
    assert_eq!(missing(&index, V, none).unwrap(), 1);
    // An analysis of an older version does not make a missing track done.
    index.store_analysis(&gone, V - 1, "{}".to_owned()).unwrap();
    assert_eq!(missing(&index, V, none).unwrap(), 1);

    // A drive that left: its tracks wait for it (the away count), they are not missing.
    index.set_root_available(&usb, false).unwrap();
    let away = vec![VolumeId::from_stored(USB)];
    assert_eq!(missing(&index, V, &away).unwrap(), 1);
    // Unavailable on a drive the folders do not know as away: a folder that cannot be
    // listed, so the files are not reachable either.
    assert_eq!(missing(&index, V, none).unwrap(), 2);

    // A rescan that lists the folder again makes its files available, and the count drops.
    index.set_root_available(&disk, true).unwrap();
    assert_eq!(missing(&index, V, &away).unwrap(), 0);
}

#[test]
fn a_rescan_that_removes_the_gone_copy_ends_the_missing_count() {
    let (index, _dir) = open("missing-rescan");
    let disk = root(DISK);
    let usb = root(USB);
    // One track, two copies: the primary is the first in volume order (DISK).
    let id = track(&index, &disk, "song.flac", 1, SECOND);
    file(&index, &usb, "song.flac", 100, SECOND);
    index
        .attach_audio_key(KeyedLocation {
            location: key(&usb, "song.flac"),
            key: AudioKey::Packets(1),
            tags: tags(),
        })
        .unwrap();
    let lonely = track(&index, &disk, "lonely.flac", 2, SECOND);
    index
        .set_location_available(&key(&disk, "song.flac"), false)
        .unwrap();
    index
        .set_location_available(&key(&disk, "lonely.flac"), false)
        .unwrap();
    // The job reads the primary only, so the track with a copy waits too.
    assert_eq!(missing(&index, V, &[]).unwrap(), 2);
    assert!(candidates(&index, &pick(&[], &[])).unwrap().is_empty());

    // The rescan removes both gone locations: the copy becomes the primary and is due,
    // and the track with no other copy leaves the index.
    assert!(index.remove_location(key(&disk, "song.flac")).unwrap());
    assert!(index.remove_location(key(&disk, "lonely.flac")).unwrap());
    assert_eq!(missing(&index, V, &[]).unwrap(), 0);
    assert_eq!(
        ids(&candidates(&index, &pick(&[], &[])).unwrap()),
        [id.as_str()]
    );
    assert_eq!(counts(&index, V).unwrap().total, 1);
    assert_eq!(primary_volume(&index, &lonely).unwrap(), None);
}

#[test]
fn a_track_with_no_primary_location_is_missing() {
    let (index, _dir) = open("missing-none");
    let disk = root(DISK);
    let id = track(&index, &disk, "a.flac", 1, SECOND);
    let connection = rusqlite::Connection::open(index.path()).unwrap();
    connection
        .execute(
            "UPDATE tracks SET primary_location = NULL WHERE id = ?1",
            [&id],
        )
        .unwrap();
    assert_eq!(missing(&index, V, &[]).unwrap(), 1);
    index.store_analysis(&id, V, "{}".to_owned()).unwrap();
    assert_eq!(missing(&index, V, &[]).unwrap(), 0);
}

#[test]
fn the_primary_volume_names_the_drive_of_the_copy_playback_prefers() {
    let (index, _dir) = open("volume");
    let usb = root(USB);
    let one = track(&index, &usb, "one.flac", 1, SECOND);
    assert_eq!(
        primary_volume(&index, &one).unwrap(),
        Some(VolumeId::from_stored(USB))
    );
    assert_eq!(primary_volume(&index, "nothing").unwrap(), None);
}

/// One mounted volume.
struct Mounted(Option<PathBuf>);

impl VolumeLookup for Mounted {
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        Ok(self
            .0
            .iter()
            .map(|mount| VolumeInfo {
                id: Some(VolumeId::from_stored(USB)),
                mount_point: mount.clone(),
                label: None,
                kind: VolumeKind::Removable,
            })
            .collect())
    }

    fn locate(&self, path: &std::path::Path) -> Result<VolumeLocation, VolumeError> {
        Err(VolumeError::NoVolume(path.display().to_string()))
    }
}

#[test]
fn a_candidates_path_is_under_its_root_while_the_drive_is_mounted() {
    let mount = std::env::temp_dir().join("oxitide-analysis-mount");
    let candidate = Candidate {
        track: "t".to_owned(),
        root: root(USB),
        relative_path: "Artist/one.flac".to_owned(),
        size: 1,
        mtime: 1,
    };
    assert_eq!(
        candidate.path(&Mounted(Some(mount.clone()))),
        Some(mount.join("Music").join("Artist").join("one.flac"))
    );
    assert_eq!(candidate.path(&Mounted(None)), None, "the drive is away");
    let climbing = Candidate {
        relative_path: "../escape.flac".to_owned(),
        ..candidate
    };
    assert_eq!(climbing.path(&Mounted(Some(mount))), None);
}
