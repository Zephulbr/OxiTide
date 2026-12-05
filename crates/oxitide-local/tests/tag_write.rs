//! The tag write path's contract with the rest of Local (V2-D33 steps 5 and
//! 6, V2-D31): what the index holds after an edit, what a scan makes of an
//! edited file, and that a file playback has open survives being replaced.
//!
//! Every file is a copy of a committed fixture inside a temp folder. The
//! format-by-format and failure-by-failure tests live beside the code
//! (`src/tag_write/tests.rs`), where they can reach the test seams.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oxitide_core::TrackRef;
use oxitide_local::audio_key::audio_key;
use oxitide_local::index::{self, Index, LocationKey, OpenStatus};
use oxitide_local::scan::{scan, NoopObserver, ScanOptions, ScanReport};
use oxitide_local::tag_write::{
    write_tags, write_tags_and_index, CoverImage, CoverMime, Edit, TagChange, WriteError,
};
use oxitide_local::volume::{
    LibraryRoot, VolumeError, VolumeId, VolumeInfo, VolumeKind, VolumeLocation, VolumeLookup,
};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A 1x1 transparent PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-tag-write-it-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the temp dir");
        Self { path }
    }

    fn library(&self) -> PathBuf {
        self.path.join("Music")
    }

    fn database(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_into(library: &Path, relative: &str, fixture: &str) -> PathBuf {
    let target = library.join(relative);
    fs::create_dir_all(target.parent().unwrap()).expect("create the folder");
    fs::copy(Path::new(FIXTURE_DIR).join(fixture), &target).expect("copy the fixture");
    target
}

/// A volume table with one fixed volume mounted at the temp dir.
struct Volumes {
    volume: VolumeId,
    mount: PathBuf,
}

impl Volumes {
    fn new(mount: PathBuf) -> Self {
        Self {
            volume: VolumeId::from_stored("fake:volume-1"),
            mount,
        }
    }

    fn root(&self, path_in_volume: &str) -> LibraryRoot {
        LibraryRoot {
            volume: self.volume.clone(),
            path_in_volume: path_in_volume.to_owned(),
            label: None,
        }
    }
}

impl VolumeLookup for Volumes {
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        Ok(vec![VolumeInfo {
            id: Some(self.volume.clone()),
            mount_point: self.mount.clone(),
            label: Some("FAKE".to_owned()),
            kind: VolumeKind::Removable,
        }])
    }

    fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
        Err(VolumeError::NoVolume(path.display().to_string()))
    }
}

fn open_index(dir: &TempDir, name: &str) -> Index {
    let opened = Index::open(dir.database(name)).expect("open the index");
    assert_eq!(opened.status, OpenStatus::Ready);
    opened.index
}

fn run_scan(
    index: &Index,
    root: &LibraryRoot,
    volumes: &Volumes,
    prefer_folder: bool,
) -> ScanReport {
    let mut observer = NoopObserver;
    scan(
        index,
        std::slice::from_ref(root),
        volumes,
        &ScanOptions {
            prefer_folder_art: prefer_folder,
            ..ScanOptions::default()
        },
        &mut observer,
    )
}

fn location(root: &LibraryRoot, relative: &str) -> LocationKey {
    LocationKey {
        root: root.clone(),
        relative_path: relative.to_owned(),
    }
}

fn track_ref(path: &Path) -> TrackRef {
    audio_key(path).expect("the audio key").track_ref()
}

fn set(value: &str) -> Option<Edit<String>> {
    Some(Edit::Set(value.to_owned()))
}

fn change() -> TagChange {
    TagChange {
        title: set("Edited Title"),
        artists: Some(Edit::Set(vec![
            "New Artist".to_owned(),
            "Second".to_owned(),
        ])),
        album: set("Edited Album"),
        album_artist: set("Edited Album Artist"),
        track_number: Some(Edit::Set(4)),
        track_total: Some(Edit::Set(10)),
        year: set("2021"),
        genres: Some(Edit::Set(vec!["Jazz".to_owned()])),
        front_cover: Some(Edit::Set(CoverImage {
            mime: CoverMime::Png,
            data: PNG.to_vec(),
        })),
        ..TagChange::default()
    }
}

const FILES: [(&str, &str); 4] = [
    ("Album/one.flac", "tone-a.flac"),
    ("Album/two.mp3", "tone-a.mp3"),
    ("Album/three.m4a", "tone-a-aac.m4a"),
    ("Other/four.ogg", "tone-a.ogg"),
];

#[test]
fn an_edit_updates_the_index_row_without_a_rescan_and_matches_a_fresh_scan() {
    let dir = TempDir::new();
    let library = dir.library();
    let paths: Vec<PathBuf> = FILES
        .iter()
        .map(|(relative, fixture)| copy_into(&library, relative, fixture))
        .collect();
    let volumes = Volumes::new(dir.path.clone());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let first = run_scan(&index, &root, &volumes, false);
    assert_eq!(first.added, 4);
    assert_eq!(first.failed, 0, "{:?}", first.failures);

    // Edit three of the four files through the write path.
    let edited: Vec<usize> = vec![0, 1, 2];
    for &at in &edited {
        let (relative, _) = FILES[at];
        let path = &paths[at];
        let key = audio_key(path).unwrap();
        let before = index.track(&key.track_ref()).unwrap().unwrap();
        assert_eq!(before.locations.len(), 1);

        let written = write_tags_and_index(
            &index,
            &location(&root, relative),
            path,
            &change(),
            &key,
            false,
        )
        .unwrap_or_else(|error| panic!("{relative}: {error}"));
        assert_eq!(written.index_error, None, "{relative}");

        // The row follows the file: new tags, the same track, the same key.
        let after = index
            .track(&key.track_ref())
            .unwrap()
            .expect("the track is still there");
        let row = &after.locations[0];
        assert_eq!(row.title.as_deref(), Some("Edited Title"), "{relative}");
        assert_eq!(
            row.artist.as_deref(),
            Some("New Artist, Second"),
            "{relative}"
        );
        assert_eq!(
            row.album_title.as_deref(),
            Some("Edited Album"),
            "{relative}"
        );
        assert_eq!((row.track_number, row.track_total), (Some(4), Some(10)));
        assert_eq!(row.year, Some(2021));
        assert_eq!(row.genres, vec!["Jazz".to_owned()]);
        assert_eq!(row.size, fs::metadata(path).unwrap().len(), "{relative}");
        assert_eq!(row.size, written.report.size, "{relative}");
        assert_eq!(row.mtime, written.report.mtime, "{relative}");
        assert_eq!(after.format.sample_rate, before.format.sample_rate);

        // Search sees the new title, not the old one.
        assert_eq!(
            index.search_hits("Edited", 10).unwrap().tracks.len(),
            at + 1
        );
    }

    // A scan right after the edits finds nothing to do: every file's size and
    // modification time match its row.
    let rescan = run_scan(&index, &root, &volumes, false);
    assert_eq!(rescan.unchanged, 4, "{:?}", rescan.failures);
    assert_eq!(rescan.updated, 0);
    assert_eq!(rescan.added, 0);
    assert_eq!(rescan.removed, 0);
    assert_eq!(rescan.keyed, 0);

    assert_matches_a_fresh_scan(&dir, &root, &volumes, &index, &paths);
}

/// The index looks exactly like one that scanned the files from scratch
/// (V2-D31): the same counts, and every track with the same format, duration
/// and locations.
fn assert_matches_a_fresh_scan(
    dir: &TempDir,
    root: &LibraryRoot,
    volumes: &Volumes,
    index: &Index,
    paths: &[PathBuf],
) {
    let fresh = open_index(dir, "fresh.db");
    run_scan(&fresh, root, volumes, false);
    assert_eq!(index.counts().unwrap(), fresh.counts().unwrap());
    for path in paths {
        let track = track_ref(path);
        assert_eq!(
            index.track(&track).unwrap(),
            fresh.track(&track).unwrap(),
            "{}",
            path.display()
        );
    }
}

/// A cover this large changes what a file reports about itself (a FLAC's
/// bitrate is derived from its size), so the track row has to follow.
#[test]
fn a_large_cover_leaves_the_index_equal_to_a_fresh_scan() {
    let mut data = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01,
        0x01, 0x11, 0x00, 0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
    ];
    data.extend(std::iter::repeat_n(0x5A, 300 * 1024));
    data.extend_from_slice(&[0xFF, 0xD9]);

    let dir = TempDir::new();
    let library = dir.library();
    let paths: Vec<PathBuf> = FILES
        .iter()
        .map(|(relative, fixture)| copy_into(&library, relative, fixture))
        .collect();
    let volumes = Volumes::new(dir.path.clone());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    run_scan(&index, &root, &volumes, false);
    for (&(relative, _), path) in FILES.iter().zip(&paths) {
        let key = audio_key(path).unwrap();
        let written = write_tags_and_index(
            &index,
            &location(&root, relative),
            path,
            &TagChange {
                front_cover: Some(Edit::Set(CoverImage {
                    mime: CoverMime::Jpeg,
                    data: data.clone(),
                })),
                ..TagChange::default()
            },
            &key,
            false,
        )
        .unwrap_or_else(|error| panic!("{relative}: {error}"));
        assert_eq!(written.index_error, None, "{relative}");
        assert!(written.report.size > 300 * 1024);
    }
    assert_matches_a_fresh_scan(&dir, &root, &volumes, &index, &paths);
}

#[test]
fn the_art_of_an_edited_location_follows_the_scan_rules() {
    for prefer_folder in [false, true] {
        let dir = TempDir::new();
        let library = dir.library();
        let path = copy_into(&library, "Album/one.flac", "tone-a.flac");
        fs::write(library.join("Album/cover.jpg"), b"a folder image").unwrap();
        let volumes = Volumes::new(dir.path.clone());
        let root = volumes.root("Music");
        let index = open_index(&dir, "local.db");
        run_scan(&index, &root, &volumes, prefer_folder);

        let key = audio_key(&path).unwrap();
        // Embed a cover, then remove it again: the art moves between the
        // embedded image and the folder image as a scan would move it.
        for edit in [
            Edit::Set(CoverImage {
                mime: CoverMime::Png,
                data: PNG.to_vec(),
            }),
            Edit::Clear,
        ] {
            let change = TagChange {
                front_cover: Some(edit),
                ..TagChange::default()
            };
            let written = write_tags_and_index(
                &index,
                &location(&root, "Album/one.flac"),
                &path,
                &change,
                &key,
                prefer_folder,
            )
            .unwrap();
            assert_eq!(written.index_error, None);

            let fresh = open_index(&dir, &format!("fresh-{prefer_folder}.db"));
            run_scan(&fresh, &root, &volumes, prefer_folder);
            assert_eq!(
                index.track(&key.track_ref()).unwrap(),
                fresh.track(&key.track_ref()).unwrap(),
                "prefer_folder = {prefer_folder}"
            );
            assert_eq!(index.counts().unwrap(), fresh.counts().unwrap());
            drop(fresh);
            fs::remove_file(dir.database(&format!("fresh-{prefer_folder}.db"))).ok();
        }
    }
}

/// An edit that puts a second album in a folder takes the folder image away from the
/// edited file (V2-D30): a folder of several albums has no image of its own. The file
/// that still has it is the next scan's to fix, and then the index is a fresh scan's.
#[test]
fn an_edit_that_makes_a_second_album_in_a_folder_keeps_the_embedded_cover() {
    let dir = TempDir::new();
    let library = dir.library();
    let one = copy_into(&library, "Mixed/one.flac", "tone-a.flac");
    let two = copy_into(&library, "Mixed/two.flac", "tone-b.flac");
    fs::write(library.join("Mixed/cover.jpg"), b"a folder image").unwrap();
    let volumes = Volumes::new(dir.path.clone());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    run_scan(&index, &root, &volumes, true);

    let album_change = |album: &str| TagChange {
        album: set(album),
        album_artist: set(&format!("{album} Band")),
        front_cover: Some(Edit::Set(CoverImage {
            mime: CoverMime::Png,
            data: PNG.to_vec(),
        })),
        ..TagChange::default()
    };
    let art_origin =
        |path: &Path| index.track(&track_ref(path)).unwrap().unwrap().locations[0].art_origin;
    let edit = |relative: &str, path: &Path, album: &str| {
        let written = write_tags_and_index(
            &index,
            &location(&root, relative),
            path,
            &album_change(album),
            &audio_key(path).unwrap(),
            true,
        )
        .unwrap();
        assert_eq!(written.index_error, None, "{relative}");
    };
    // The fixtures name albums of their own. Both files go into one album first; by
    // the second edit the folder holds one album, so that file gets the image.
    edit("Mixed/one.flac", &one, "First");
    edit("Mixed/two.flac", &two, "First");
    assert_eq!(art_origin(&two), Some(index::ArtOrigin::Folder));
    // A scan gives every file of the one-album folder the image.
    run_scan(&index, &root, &volumes, false);
    run_scan(&index, &root, &volumes, true);
    assert_eq!(art_origin(&one), Some(index::ArtOrigin::Folder));

    edit("Mixed/two.flac", &two, "Second");
    assert_eq!(art_origin(&one), Some(index::ArtOrigin::Folder));
    assert_eq!(art_origin(&two), Some(index::ArtOrigin::Embedded));

    let rescan = run_scan(&index, &root, &volumes, true);
    assert_eq!((rescan.unchanged, rescan.art_rechosen), (2, 1));
    assert_eq!(art_origin(&one), Some(index::ArtOrigin::Embedded));
    let fresh = open_index(&dir, "fresh.db");
    run_scan(&fresh, &root, &volumes, true);
    assert_eq!(index.counts().unwrap(), fresh.counts().unwrap());
    for path in [&one, &two] {
        assert_eq!(
            index.track(&track_ref(path)).unwrap(),
            fresh.track(&track_ref(path)).unwrap()
        );
    }
}

#[test]
fn a_location_the_index_does_not_know_is_not_added() {
    let dir = TempDir::new();
    let library = dir.library();
    let path = copy_into(&library, "Album/one.flac", "tone-a.flac");
    let volumes = Volumes::new(dir.path.clone());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    // Never scanned.
    let key = audio_key(&path).unwrap();
    let written = write_tags_and_index(
        &index,
        &location(&root, "Album/one.flac"),
        &path,
        &change(),
        &key,
        false,
    )
    .expect("the file is written");
    assert!(written.index_error.is_some(), "no row to update");
    assert_eq!(index.counts().unwrap(), index::Counts::default());
    // The file itself did change; a later scan picks it up.
    let report = run_scan(&index, &root, &volumes, false);
    assert_eq!(report.added, 1);
}

#[test]
fn a_leftover_copy_beside_an_edited_file_is_removed_by_the_next_scan() {
    let dir = TempDir::new();
    let library = dir.library();
    let path = copy_into(&library, "Album/one.flac", "tone-a.flac");
    let volumes = Volumes::new(dir.path.clone());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    run_scan(&index, &root, &volumes, false);

    // A write that stopped halfway leaves `.<name>.oxitide-tmp`.
    let leftover = library.join("Album/.one.flac.oxitide-tmp");
    fs::write(&leftover, b"half a copy").unwrap();
    let report = run_scan(&index, &root, &volumes, false);
    assert_eq!(report.leftovers_removed, 1, "{:?}", report.failures);
    assert!(!leftover.exists());
    assert!(path.exists());

    // And a refused write leaves none behind.
    let wrong = audio_key(&copy_into(&library, "Other/two.flac", "tone-b.flac")).unwrap();
    let error = write_tags(&path, &change(), &wrong).unwrap_err();
    assert!(matches!(error, WriteError::Stale), "{error}");
    assert!(!library.join("Album/.one.flac.oxitide-tmp").exists());
}

#[cfg(windows)]
mod playing {
    use std::fs::File;
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use oxitide_local::audio_key::{audio_key_from_source, AudioKey};
    use oxitide_local::tag_write::ReplaceMethod;

    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_DELETE: u32 = 4;

    /// How the engine opens a local file (`oxitide-audio/src/local.rs`:
    /// `std::fs::File::open`), and the explicit minimum a player needs.
    fn open_like_playback(path: &Path, explicit: bool) -> File {
        if explicit {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                .open(path)
                .expect("open with read and delete sharing")
        } else {
            File::open(path).expect("open like the engine")
        }
    }

    /// A file being played keeps reading cleanly while a write replaces it:
    /// the handle stays on the old contents, the path has the new ones.
    #[test]
    fn a_file_playback_has_open_survives_being_replaced() {
        for fixture in ["tone-a.flac", "tone-a.mp3", "tone-a-aac.m4a", "tone-a.ogg"] {
            for explicit in [false, true] {
                let dir = TempDir::new();
                let extension = Path::new(fixture).extension().unwrap().to_str().unwrap();
                let path = copy_into(&dir.library(), &format!("Album/song.{extension}"), fixture);
                let original = fs::read(&path).unwrap();
                let key: AudioKey = audio_key(&path).unwrap();

                let mut handle = open_like_playback(&path, explicit);
                // Playback has read the start of the file.
                let mut head = vec![0u8; original.len() / 3];
                handle.read_exact(&mut head).unwrap();
                assert_eq!(head, original[..head.len()]);

                // The edit goes through while the file is open.
                let report = write_tags(&path, &change(), &key)
                    .unwrap_or_else(|error| panic!("{fixture} (explicit {explicit}): {error}"));
                assert_eq!(report.replaced, ReplaceMethod::ReplaceFile, "{fixture}");

                // The handle reads on, from the old file, without an error.
                let mut rest = Vec::new();
                handle.read_to_end(&mut rest).unwrap();
                head.extend(rest);
                assert_eq!(
                    head, original,
                    "{fixture}: the open handle saw a mixed file"
                );

                // The path is the new file: other tags, the same audio.
                let after = fs::read(&path).unwrap();
                assert_ne!(after, original, "{fixture}");
                assert_eq!(audio_key(&path).unwrap(), key, "{fixture}");

                // The old handle still decodes as the old file: its audio key
                // is the same one, read through the handle.
                handle.seek_to_start();
                let ext = path.extension().and_then(|e| e.to_str());
                assert_eq!(
                    audio_key_from_source(handle, ext).unwrap(),
                    key,
                    "{fixture}"
                );
            }
        }
    }

    trait SeekToStart {
        fn seek_to_start(&mut self);
    }

    impl SeekToStart for File {
        fn seek_to_start(&mut self) {
            use std::io::{Seek, SeekFrom};
            self.seek(SeekFrom::Start(0)).unwrap();
        }
    }
}

#[test]
fn the_editor_reads_the_fields_the_index_does_not_carry_and_names_the_writable_formats() {
    let dir = TempDir::new();
    let library = dir.library();
    let flac = copy_into(&library, "a.flac", "tone-a.flac");
    let change = TagChange {
        composer: Some(Edit::Set("Some Composer".to_owned())),
        comment: Some(Edit::Set("a comment".to_owned())),
        year: Some(Edit::Set("2019-05-01".to_owned())),
        ..TagChange::default()
    };
    write_tags(&flac, &change, &audio_key(&flac).unwrap()).expect("the write");

    let read = oxitide_local::tags::read_editable(&flac).expect("the editor read");
    assert_eq!(read.composer.as_deref(), Some("Some Composer"));
    assert_eq!(read.comment.as_deref(), Some("a comment"));
    assert_eq!(read.date.as_deref(), Some("2019-05-01"));
    assert_eq!(read.tags.year, Some(2019));
    assert!(read.cover.is_none());

    let year_only = TagChange {
        year: Some(Edit::Set("2020".to_owned())),
        ..TagChange::default()
    };
    write_tags(&flac, &year_only, &audio_key(&flac).unwrap()).expect("the write");
    assert_eq!(
        oxitide_local::tags::read_editable(&flac)
            .unwrap()
            .date
            .as_deref(),
        Some("2020")
    );

    use oxitide_local::tag_write::{copy_path, writable_format};
    for (fixture, format) in [
        ("tone-a.flac", Some("flac")),
        ("tone-a.mp3", Some("mp3")),
        ("tone-a-aac.m4a", Some("m4a")),
        ("tone-a.ogg", Some("ogg")),
        ("tone-a.wav", None),
        ("tone-a.aiff", None),
    ] {
        assert_eq!(writable_format(Path::new(fixture)), format, "{fixture}");
    }
    assert_eq!(
        copy_path(Path::new("Music/a.flac")),
        Some(PathBuf::from("Music/.a.flac.oxitide-tmp"))
    );
}
