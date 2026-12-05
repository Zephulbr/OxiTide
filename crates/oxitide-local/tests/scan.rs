//! The scanner (V2-D7, V2-D8, V2-D9, V2-D30, V2-D32, V2-D33, §7).
//!
//! Every test builds a library in a temp directory from copies of the committed
//! fixtures. A fake [`VolumeLookup`] makes a volume disappear where the test
//! needs it, and a counting [`ScanFiles`] records every file the scan opens, so
//! "a no-change rescan opens no file" is a count and not a stopwatch.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, Tag, TagExt};
use oxitide_core::TrackRef;
use oxitide_local::audio_key::{AudioKey, AudioKeyError};
use oxitide_local::index::{self, ArtOrigin, Index, LocationKey, OpenStatus};
use oxitide_local::scan::{
    scan, scan_with_files, FailureKind, NoopObserver, ScanEntry, ScanFiles, ScanObserver,
    ScanOptions, ScanProgress, ScanReport, SystemFiles,
};
use oxitide_local::tags::{self, Cover, FileTags, TagError};
use oxitide_local::volume::{
    LibraryRoot, VolumeError, VolumeId, VolumeInfo, VolumeKind, VolumeLocation, VolumeLookup,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A 1x1 transparent PNG; only its bytes and presence matter here.
const COVER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// A scratch directory that does not outlive the test. No `tempfile` crate:
/// the set of dependencies is deliberately small.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-scan-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn database(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn library(&self) -> PathBuf {
        self.path.join("Music")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURE_DIR).join(name)
}

/// Copies a fixture into the library at `relative`, creating its folders.
fn copy_into(library: &Path, relative: &str, fixture_name: &str) -> PathBuf {
    let target = library.join(relative);
    fs::create_dir_all(target.parent().expect("the file has a folder")).expect("create the folder");
    fs::copy(fixture(fixture_name), &target).expect("copy the fixture");
    target
}

fn read_only(index: &Index) -> Connection {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(index.path(), flags).expect("open the index read-only")
}

/// Every id of one table, for the rebuild guarantee.
fn ids(index: &Index, table: &str) -> Vec<String> {
    let connection = read_only(index);
    let mut statement = connection
        .prepare(&format!("SELECT id FROM {table} ORDER BY id"))
        .expect("prepare the id query");
    statement
        .query_map([], |row| row.get(0))
        .expect("run the id query")
        .collect::<rusqlite::Result<Vec<String>>>()
        .expect("read the ids")
}

fn paths(index: &Index, root: &LibraryRoot) -> Vec<String> {
    index
        .root_locations(root)
        .expect("list the root")
        .into_iter()
        .map(|location| location.relative_path)
        .collect()
}

/// The track of a path, or `None` when it is not indexed or still indexing.
fn indexed_track(
    index: &Index,
    root: &LibraryRoot,
    relative_path: &str,
    path: &Path,
) -> Option<TrackRef> {
    let metadata = fs::metadata(path).expect("read the file's metadata");
    index
        .unchanged(
            &LocationKey {
                root: root.clone(),
                relative_path: relative_path.to_owned(),
            },
            metadata.len(),
            index::mtime_nanos(metadata.modified().expect("the file's mtime")),
        )
        .expect("read the location")
        .and_then(|found| found.track)
}

fn track_of(index: &Index, id: &str) -> Option<oxitide_local::index::LocalTrack> {
    index
        .track(&TrackRef::new("local", id).expect("a local ref"))
        .expect("read the track")
}

/// The track id of an indexed path, or `None` while it is still indexing.
fn track_id_at(index: &Index, relative_path: &str) -> Option<String> {
    let connection = read_only(index);
    connection
        .query_row(
            "SELECT track_id FROM locations WHERE relative_path = ?1",
            [relative_path],
            |row| row.get(0),
        )
        .optional()
        .expect("read the location")
        .flatten()
}

/// A volume table the test can detach and attach, like a USB drive.
struct FakeVolumes {
    volume: VolumeId,
    mount: PathBuf,
    present: RefCell<bool>,
}

impl FakeVolumes {
    fn new(mount: PathBuf) -> Self {
        Self {
            volume: VolumeId::from_stored("fake:volume-1"),
            mount,
            present: RefCell::new(true),
        }
    }

    fn detach(&self) {
        *self.present.borrow_mut() = false;
    }

    fn attach(&self) {
        *self.present.borrow_mut() = true;
    }

    fn root(&self, path_in_volume: &str) -> LibraryRoot {
        LibraryRoot {
            volume: self.volume.clone(),
            path_in_volume: path_in_volume.to_owned(),
            label: None,
        }
    }
}

impl VolumeLookup for FakeVolumes {
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        if !*self.present.borrow() {
            return Ok(Vec::new());
        }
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

/// What one scan asked the filesystem for.
#[derive(Default)]
struct Calls {
    tags: RefCell<Vec<PathBuf>>,
    keys: RefCell<Vec<PathBuf>>,
    images: RefCell<Vec<PathBuf>>,
    dirs: RefCell<Vec<PathBuf>>,
    folder_covers: RefCell<Vec<PathBuf>>,
    removals: RefCell<Vec<PathBuf>>,
}

impl Calls {
    fn audio(&self) -> Vec<PathBuf> {
        let mut all = self.tags.borrow().clone();
        all.extend(self.keys.borrow().iter().cloned());
        all
    }

    fn reset(&self) {
        self.tags.borrow_mut().clear();
        self.keys.borrow_mut().clear();
        self.images.borrow_mut().clear();
        self.dirs.borrow_mut().clear();
        self.folder_covers.borrow_mut().clear();
        self.removals.borrow_mut().clear();
    }

    /// How often each directory was listed.
    fn dir_counts(&self) -> Vec<(PathBuf, usize)> {
        let mut counts: BTreeMap<PathBuf, usize> = BTreeMap::new();
        for dir in self.dirs.borrow().iter() {
            *counts.entry(dir.clone()).or_default() += 1;
        }
        counts.into_iter().collect()
    }
}

/// The real filesystem, recording every call.
struct CountingFiles {
    calls: Calls,
}

impl CountingFiles {
    fn new() -> Self {
        Self {
            calls: Calls::default(),
        }
    }
}

impl ScanFiles for CountingFiles {
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<ScanEntry>> {
        self.calls.dirs.borrow_mut().push(dir.to_path_buf());
        SystemFiles.read_dir(dir)
    }

    fn read_tags_and_cover(&self, path: &Path) -> Result<(FileTags, Option<Cover>), TagError> {
        self.calls.tags.borrow_mut().push(path.to_path_buf());
        SystemFiles.read_tags_and_cover(path)
    }

    fn audio_key(&self, path: &Path) -> Result<AudioKey, AudioKeyError> {
        self.calls.keys.borrow_mut().push(path.to_path_buf());
        SystemFiles.audio_key(path)
    }

    fn folder_cover(&self, dir: &Path) -> Option<PathBuf> {
        self.calls
            .folder_covers
            .borrow_mut()
            .push(dir.to_path_buf());
        SystemFiles.folder_cover(dir)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.calls.images.borrow_mut().push(path.to_path_buf());
        SystemFiles.read(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.calls.removals.borrow_mut().push(path.to_path_buf());
        SystemFiles.remove_file(path)
    }
}

fn open_index(dir: &TempDir, name: &str) -> Index {
    let opened = Index::open(dir.database(name)).expect("open the index");
    assert_eq!(opened.status, OpenStatus::Ready);
    opened.index
}

fn run_scan(index: &Index, root: &LibraryRoot, volumes: &FakeVolumes) -> ScanReport {
    let mut observer = NoopObserver;
    scan(
        index,
        std::slice::from_ref(root),
        volumes,
        &ScanOptions::default(),
        &mut observer,
    )
}

/// Replaces a file's primary tag with the fields `change` writes.
fn rewrite(path: &Path, change: impl FnOnce(&mut Tag)) {
    let file = lofty::read_from_path(path).expect("lofty reads the file");
    let mut tag = Tag::new(file.primary_tag_type());
    change(&mut tag);
    tag.save_to_path(path, WriteOptions::default())
        .expect("lofty writes the tag");
}

fn insert(tag: &mut Tag, key: ItemKey, value: &str) {
    assert!(
        tag.insert_text(key, value.to_owned()),
        "{key:?} is not supported by {:?}",
        tag.tag_type()
    );
}

fn add_picture(path: &Path, data: &[u8]) {
    let file = lofty::read_from_path(path).expect("lofty reads the file");
    let mut tag = file
        .primary_tag()
        .cloned()
        .unwrap_or_else(|| Tag::new(file.primary_tag_type()));
    tag.push_picture(
        Picture::unchecked(data.to_vec())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(path, WriteOptions::default())
        .expect("lofty writes the cover");
}

// ---------------------------------------------------------------------------
// The first scan, the unchanged rescan, and identity through changes
// ---------------------------------------------------------------------------

#[test]
fn a_first_scan_lists_and_keys_every_audio_file() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.flac", "tone-a.flac"),
        ("Album/two.mp3", "tone-a.mp3"),
        ("Album/three.wav", "tone-a.wav"),
        ("Album/Disc 2/four.m4a", "tone-a-aac.m4a"),
        ("Album/Disc 2/five.ogg", "tone-a.ogg"),
    ] {
        copy_into(&library, relative, fixture_name);
    }
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 5);
    assert_eq!(report.added, 5);
    assert_eq!(report.keyed, 5);
    assert_eq!(report.unchanged, 0);
    assert_eq!(report.removed, 0);
    assert_eq!(report.failed, 0, "{:?}", report.failures);
    assert_eq!(report.unavailable_roots, Vec::<LibraryRoot>::new());
    assert!(report.error.is_none(), "{:?}", report.error);

    let counts = index.counts().expect("counts");
    assert_eq!(counts.tracks, 5);
    assert_eq!(counts.locations, 5);
    assert_eq!(counts.indexing, 0, "every file was keyed");
    assert_eq!(counts.search, 5);

    for id in ids(&index, "tracks") {
        let track = track_of(&index, &id).expect("a track of the first scan");
        assert_eq!(track.locations.len(), 1);
        assert!(track.locations[0].available);
        assert!(track.format.codec.is_some(), "{id}: {:?}", track.format);
    }
    assert_eq!(
        paths(&index, &root),
        [
            "Album/Disc 2/five.ogg",
            "Album/Disc 2/four.m4a",
            "Album/one.flac",
            "Album/three.wav",
            "Album/two.mp3"
        ]
    );
}

#[test]
fn a_no_change_rescan_opens_no_file_and_lists_each_directory_once() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.flac", "tone-a.flac"),
        ("Album/Sub/two.mp3", "tone-a.mp3"),
    ] {
        copy_into(&library, relative, fixture_name);
    }
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let files = CountingFiles::new();

    let mut observer = NoopObserver;
    let first = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(first.added, 2);
    assert_eq!(first.keyed, 2);
    assert_eq!(files.calls.audio().len(), 4, "tags and keys of two files");

    files.calls.reset();
    let second = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(second.seen, 2);
    assert_eq!(second.unchanged, 2);
    assert_eq!(second.added, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.removed, 0);
    assert_eq!(second.keyed, 0);
    assert_eq!(second.failed, 0, "{:?}", second.failures);
    assert!(
        files.calls.audio().is_empty(),
        "a no-change rescan opened {:?}",
        files.calls.audio()
    );
    assert!(files.calls.images.borrow().is_empty());
    assert!(files.calls.folder_covers.borrow().is_empty());
    assert!(files.calls.removals.borrow().is_empty());

    let dirs = files.calls.dir_counts();
    assert_eq!(dirs.len(), 3, "the root, Album and Album/Sub: {dirs:?}");
    for (dir, count) in dirs {
        assert_eq!(count, 1, "{dir:?} was listed more than once");
    }
}

#[test]
fn relative_paths_keep_the_file_name_case_and_accept_any_extension_case() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/Mixed Case.FLAC", "tone-a.flac");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.added, 1);
    assert_eq!(paths(&index, &root), ["Album/Mixed Case.FLAC"]);
    let id = track_id_at(&index, "Album/Mixed Case.FLAC").expect("the location is keyed");
    assert!(track_of(&index, &id).is_some());
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_valid_unicode_is_reported_and_skipped() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = TempDir::new();
    let library = dir.library();
    let album = library.join("Album");
    fs::create_dir_all(&album).expect("create the album folder");
    fs::copy(
        fixture("tone-a.flac"),
        album.join(OsStr::from_bytes(b"bad-\xff.flac")),
    )
    .expect("copy the fixture");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 0);
    assert_eq!(report.added, 0);
    assert_eq!(report.failed, 1);
    let failure = &report.failures[0];
    assert_eq!(failure.kind, FailureKind::Entry);
    assert!(failure.reason.contains("not valid Unicode"));
    assert!(failure.relative_path.starts_with("Album/bad-"));
    assert_eq!(index.counts().unwrap().locations, 0);
}

#[test]
fn a_moved_or_renamed_file_keeps_its_track_id() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    copy_into(&library, "Album/two.flac", "tone-b.flac");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    run_scan(&index, &root, &volumes);
    let before = ids(&index, "tracks");
    assert_eq!(before.len(), 2);
    let one = indexed_track(
        &index,
        &root,
        "Album/one.flac",
        &library.join("Album/one.flac"),
    )
    .expect("the location is keyed");

    fs::rename(
        library.join("Album/one.flac"),
        library.join("Album/renamed.flac"),
    )
    .expect("rename the file");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.added, 1);
    assert_eq!(report.removed, 1);
    assert_eq!(report.updated, 0);
    assert_eq!(ids(&index, "tracks"), before, "a move keeps every id");

    let renamed = indexed_track(
        &index,
        &root,
        "Album/renamed.flac",
        &library.join("Album/renamed.flac"),
    )
    .expect("the renamed location is keyed");
    assert_eq!(renamed, one);
    assert_eq!(
        paths(&index, &root),
        ["Album/renamed.flac", "Album/two.flac"]
    );
}

#[test]
fn a_retag_keeps_the_track_id_and_updates_the_tags() {
    let dir = TempDir::new();
    let library = dir.library();
    let file = copy_into(&library, "Album/one.flac", "tone-a.flac");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    run_scan(&index, &root, &volumes);
    let before = ids(&index, "tracks");
    assert_eq!(before.len(), 1);

    rewrite(&file, |tag| {
        insert(tag, ItemKey::TrackTitle, "A new title");
        insert(tag, ItemKey::TrackArtist, "A new artist");
        insert(tag, ItemKey::AlbumTitle, "A new album");
        insert(tag, ItemKey::AlbumArtist, "A new artist");
    });

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.updated, 1);
    assert_eq!(report.added, 0);
    assert_eq!(report.keyed, 1, "the tag edit forces the key check");
    assert_eq!(report.failed, 0, "{:?}", report.failures);
    assert_eq!(ids(&index, "tracks"), before);

    let file_tags = tags::read_tags(&file).expect("read the retagged file");
    let album = tags::album_ref(&file_tags.album_key("Album").expect("an album key"));
    let locations = index.album_locations(&album).expect("read the album");
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0].title.as_deref(), Some("A new title"));
    assert_eq!(locations[0].artist.as_deref(), Some("A new artist"));
    assert_eq!(
        locations[0].track,
        Some(TrackRef::new("local", &before[0]).unwrap())
    );
}

#[test]
fn a_deleted_files_location_is_removed() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    copy_into(&library, "Album/two.mp3", "tone-a.mp3");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    run_scan(&index, &root, &volumes);
    assert_eq!(index.counts().unwrap().tracks, 2);
    let id = track_id_at(&index, "Album/two.mp3").expect("the MP3 is keyed");
    let deleted = index
        .track(&TrackRef::new("local", &id).expect("a local ref"))
        .expect("read the deleted track")
        .expect("the deleted track exists");
    assert_eq!(deleted.locations.len(), 1);

    fs::remove_file(library.join("Album/two.mp3")).expect("delete the MP3");
    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.removed, 1);
    assert_eq!(report.added, 0);
    assert_eq!(paths(&index, &root), ["Album/one.flac"]);
    let counts = index.counts().unwrap();
    assert_eq!(counts.locations, 1);
    assert_eq!(counts.tracks, 1, "a track with no locations is gone");
    assert!(index.track(&deleted.track).unwrap().is_none());
}

#[test]
fn the_same_audio_in_two_folders_is_one_track_with_two_locations() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    copy_into(&library, "Hits/one.flac", "tone-a.flac");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.added, 2);
    assert_eq!(report.keyed, 2);
    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 1);
    assert_eq!(counts.locations, 2);
    let id = ids(&index, "tracks").pop().expect("one track");
    let track = track_of(&index, &id).expect("the track");
    assert_eq!(track.locations.len(), 2);
    assert_eq!(paths(&index, &root), ["Album/one.flac", "Hits/one.flac"]);
}

#[test]
fn an_absent_volume_removes_nothing_and_its_return_needs_no_reread() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    copy_into(&library, "Album/two.mp3", "tone-a.mp3");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    run_scan(&index, &root, &volumes);
    let before = index.counts().expect("counts");
    let track_ids = ids(&index, "tracks");
    let files = CountingFiles::new();

    volumes.detach();
    let mut observer = NoopObserver;
    let absent = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(absent.unavailable_roots, vec![root.clone()]);
    assert_eq!(absent.seen, 0);
    assert_eq!(absent.added, 0);
    assert_eq!(absent.removed, 0);
    assert_eq!(absent.keyed, 0);
    assert_eq!(
        index.counts().expect("counts"),
        before,
        "nothing was removed"
    );
    assert!(files.calls.audio().is_empty());
    for id in &track_ids {
        let track = track_of(&index, id).expect("the track is kept");
        assert!(track.locations.iter().all(|location| !location.available));
    }

    volumes.attach();
    files.calls.reset();
    let returned = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(returned.unchanged, 2);
    assert_eq!(returned.keyed, 0);
    assert_eq!(returned.added, 0);
    assert!(
        files.calls.audio().is_empty(),
        "the returning volume was read again: {:?}",
        files.calls.audio()
    );
    for id in &track_ids {
        let track = track_of(&index, id).expect("the track is back");
        assert!(track.locations.iter().all(|location| location.available));
    }
}

#[test]
fn a_partly_unreadable_file_gets_a_meta_key_and_is_reported() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/truncated.wav", "truncated.wav");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 1);
    assert_eq!(report.added, 1, "{:?}", report.failures);
    assert_eq!(report.keyed, 1, "{:?}", report.failures);
    assert_eq!(report.unreliable, 1);
    assert_eq!(report.failed, 0);
    let failure = report
        .failures
        .iter()
        .find(|failure| failure.kind == FailureKind::Unreliable)
        .expect("the unreliable file is listed");
    assert_eq!(failure.relative_path, "Album/truncated.wav");
    assert!(failure.reason.contains("cannot be identified reliably"));

    let id = ids(&index, "tracks").pop().expect("one track");
    assert!(id.starts_with('m'), "not a meta key: {id}");
    assert_eq!(index.counts().unwrap().indexing, 0);

    // The keyed meta file needs no read on the next scan.
    let files = CountingFiles::new();
    let mut observer = NoopObserver;
    let second = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(second.unchanged, 1);
    assert!(files.calls.audio().is_empty());
}

// ---------------------------------------------------------------------------
// The walk's filters, leftovers and artwork
// ---------------------------------------------------------------------------

#[test]
fn non_audio_files_and_unsupported_extensions_are_ignored() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/real.flac", "tone-a.flac");
    fs::create_dir_all(library.join("Album")).unwrap();
    fs::write(library.join("Album/notes.txt"), b"notes").unwrap();
    fs::write(library.join("Album/book.pdf"), b"%PDF").unwrap();
    fs::write(library.join("Album/broken.mp3"), b"this is not audio\n").unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 2, "the real file and the broken .mp3");
    assert_eq!(report.added, 1);
    assert_eq!(report.failed, 1);
    assert_eq!(report.failures.len(), 1, "{:?}", report.failures);
    assert_eq!(report.failures[0].relative_path, "Album/broken.mp3");
    assert_eq!(report.failures[0].kind, FailureKind::Tags);
    assert_eq!(paths(&index, &root), ["Album/real.flac"]);
    assert_eq!(index.counts().unwrap().locations, 1);
}

#[test]
fn a_leftover_temp_file_is_removed_and_lookalikes_are_not() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    let album = library.join("Album");
    let leftover = album.join(".one.flac.oxitide-tmp");
    fs::write(&leftover, b"a crashed tag write").unwrap();
    let user_file = album.join("one.flac.oxitide-tmp");
    fs::write(&user_file, b"the user's own file").unwrap();
    let no_extension = album.join(".notes.oxitide-tmp");
    fs::write(&no_extension, b"not a temp file of ours").unwrap();
    let wrong_suffix = album.join(".one.flac.oxitide-tmp.bak");
    fs::write(&wrong_suffix, b"still the user's").unwrap();
    let directory = album.join(".two.flac.oxitide-tmp");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("inside.txt"), b"x").unwrap();

    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.leftovers_removed, 1, "{:?}", report.failures);
    assert!(!leftover.exists(), "the leftover is gone");
    assert!(
        user_file.exists(),
        "a file without the leading dot is the user's"
    );
    assert!(
        no_extension.exists(),
        "an original with no extension is not ours"
    );
    assert!(wrong_suffix.exists());
    assert!(directory.exists(), "a directory is never deleted");
    assert_eq!(paths(&index, &root), ["Album/one.flac"]);
}

/// A copy whose original is missing may be the only copy of the file (a tag
/// write stopped between removing the original and moving the copy in): the
/// scan keeps it, byte for byte, and says so.
#[test]
fn a_leftover_whose_original_is_missing_is_kept_and_reported() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    let album = library.join("Album");
    let only_copy = album.join(".gone.flac.oxitide-tmp");
    fs::write(&only_copy, b"the only copy of gone.flac").unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.leftovers_removed, 0);
    assert_eq!(report.failed, 0, "keeping it is not a failed file");
    let kept: Vec<_> = report
        .failures
        .iter()
        .filter(|failure| failure.kind == FailureKind::LeftoverKept)
        .collect();
    assert_eq!(kept.len(), 1, "{:?}", report.failures);
    assert_eq!(kept[0].relative_path, "Album/.gone.flac.oxitide-tmp");
    assert_eq!(fs::read(&only_copy).unwrap(), b"the only copy of gone.flac");
    assert!(!album.join("gone.flac").exists(), "it is not renamed");
    assert_eq!(paths(&index, &root), ["Album/one.flac"], "nor indexed");

    // Scanning again keeps it again.
    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.leftovers_removed, 0);
    assert!(only_copy.exists());
}

/// The filesystem, except that it cannot say whether a file exists.
struct CannotStat;

impl ScanFiles for CannotStat {
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<ScanEntry>> {
        SystemFiles.read_dir(dir)
    }

    fn read_tags_and_cover(&self, path: &Path) -> Result<(FileTags, Option<Cover>), TagError> {
        SystemFiles.read_tags_and_cover(path)
    }

    fn audio_key(&self, path: &Path) -> Result<AudioKey, AudioKeyError> {
        SystemFiles.audio_key(path)
    }

    fn folder_cover(&self, dir: &Path) -> Option<PathBuf> {
        SystemFiles.folder_cover(dir)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        SystemFiles.read(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        SystemFiles.remove_file(path)
    }

    fn exists(&self, _path: &Path) -> io::Result<bool> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "access denied",
        ))
    }
}

#[test]
fn a_leftover_whose_original_cannot_be_checked_is_kept() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/one.flac", "tone-a.flac");
    // The original IS there, but the scan cannot confirm it.
    let leftover = library.join("Album/.one.flac.oxitide-tmp");
    fs::write(&leftover, b"a copy").unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let mut observer = NoopObserver;
    let report = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &CannotStat,
    );
    assert_eq!(report.leftovers_removed, 0);
    assert!(
        report
            .failures
            .iter()
            .any(|failure| failure.kind == FailureKind::LeftoverKept
                && failure.reason.contains("cannot tell")),
        "{:?}",
        report.failures
    );
    assert_eq!(fs::read(&leftover).unwrap(), b"a copy");
}

#[test]
fn embedded_cover_and_folder_image_follow_the_option() {
    let dir = TempDir::new();
    let library = dir.library();
    let plain = copy_into(&library, "Album/plain.flac", "tone-a.flac");
    let _plain_other = copy_into(&library, "Album/other.flac", "tone-b.flac");
    let embedded = copy_into(&library, "Album/embedded.flac", "tone-a-no-md5.flac");
    add_picture(&embedded, COVER_PNG);
    let folder_image = library.join("Album/cover.jpg");
    fs::write(&folder_image, b"the folder cover bytes").unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");

    let file_tags = tags::read_tags(&plain).expect("read the plain file");
    let album = tags::album_ref(&file_tags.album_key("Album").expect("an album key"));

    // The default: embedded first, the folder image as the fallback.
    let index = open_index(&dir, "local-embedded.db");
    let files = CountingFiles::new();
    let mut observer = NoopObserver;
    let report = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(report.added, 3);
    let locations = index.album_locations(&album).expect("read the album");
    assert_eq!(locations.len(), 3);
    for location in &locations {
        if location.relative_path == "Album/embedded.flac" {
            assert_eq!(location.art_origin, Some(ArtOrigin::Embedded));
            assert_eq!(location.art, Some(tags::art_ref(COVER_PNG)));
        } else {
            assert_eq!(location.art_origin, Some(ArtOrigin::Folder));
            assert_eq!(location.art, Some(tags::art_ref(b"the folder cover bytes")));
        }
    }
    assert_eq!(
        files.calls.folder_covers.borrow().len(),
        1,
        "the folder image was looked for once per directory"
    );
    assert_eq!(
        files.calls.images.borrow().len(),
        1,
        "{:?}",
        files.calls.images
    );
    assert_eq!(files.calls.images.borrow()[0], folder_image);
    assert_eq!(index.counts().unwrap().art, 2, "embedded and folder");

    // The option flips the order for a second index over the same library.
    let preferred = open_index(&dir, "local-folder.db");
    let files = CountingFiles::new();
    let options = ScanOptions {
        prefer_folder_art: true,
        ..ScanOptions::default()
    };
    let report = scan_with_files(
        &preferred,
        std::slice::from_ref(&root),
        &volumes,
        &options,
        &mut observer,
        &files,
    );
    assert_eq!(report.added, 3);
    let locations = preferred.album_locations(&album).expect("read the album");
    assert_eq!(locations.len(), 3);
    for location in &locations {
        assert_eq!(location.art_origin, Some(ArtOrigin::Folder));
        assert_eq!(location.art, Some(tags::art_ref(b"the folder cover bytes")));
    }
    assert_eq!(files.calls.folder_covers.borrow().len(), 1);
    assert_eq!(files.calls.images.borrow().len(), 1);

    // A file with neither keeps no art.
    fs::remove_file(&folder_image).unwrap();
    let bare = open_index(&dir, "local-bare.db");
    let report = run_scan(&bare, &root, &volumes);
    assert_eq!(report.added, 3);
    let locations = bare.album_locations(&album).expect("read the album");
    assert_eq!(locations.len(), 3);
    for location in &locations {
        if location.relative_path == "Album/embedded.flac" {
            assert_eq!(location.art_origin, Some(ArtOrigin::Embedded));
        } else {
            assert_eq!(location.art, None);
            assert_eq!(location.art_origin, None);
        }
    }
}

/// Tags a copied fixture as a track of `album` by `album_artist`, with `cover` embedded
/// when there is one.
fn tag_album_file(path: &Path, title: &str, album: &str, album_artist: &str, cover: Option<&[u8]>) {
    rewrite(path, |tag| {
        insert(tag, ItemKey::TrackTitle, title);
        insert(tag, ItemKey::TrackArtist, album_artist);
        insert(tag, ItemKey::AlbumTitle, album);
        insert(tag, ItemKey::AlbumArtist, album_artist);
    });
    if let Some(cover) = cover {
        add_picture(path, cover);
    }
}

/// The art id and origin a path is indexed with.
fn art_at(index: &Index, relative_path: &str) -> (Option<String>, Option<String>) {
    read_only(index)
        .query_row(
            "SELECT art_id, art_origin FROM locations WHERE relative_path = ?1",
            [relative_path],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read the location's art")
}

fn embedded(cover: &[u8]) -> (Option<String>, Option<String>) {
    (
        Some(tags::art_ref(cover).id().to_owned()),
        Some("embedded".to_owned()),
    )
}

fn from_folder(image: &[u8]) -> (Option<String>, Option<String>) {
    (
        Some(tags::art_ref(image).id().to_owned()),
        Some("folder".to_owned()),
    )
}

fn scan_preferring(
    index: &Index,
    root: &LibraryRoot,
    volumes: &FakeVolumes,
    files: &CountingFiles,
    prefer_folder_art: bool,
) -> ScanReport {
    let mut observer = NoopObserver;
    let report = scan_with_files(
        index,
        std::slice::from_ref(root),
        volumes,
        &ScanOptions {
            prefer_folder_art,
            ..ScanOptions::default()
        },
        &mut observer,
        files,
    );
    assert_eq!(report.failed, 0, "{:?}", report.failures);
    assert!(report.error.is_none(), "{:?}", report.error);
    report
}

/// The owner's library: a whole collection flat in the library folder, one
/// `Folder.jpg` beside it. The image is no album's cover, so with the option on
/// each file still shows its own embedded cover, and a file without one has none.
#[test]
fn a_folder_of_several_albums_keeps_each_files_embedded_cover() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name, album, cover) in [
        ("a1.flac", "tone-a.flac", "Alpha", Some(&b"alpha cover"[..])),
        ("a2.flac", "tone-b.flac", "Alpha", Some(&b"alpha cover"[..])),
        (
            "b1.flac",
            "tone-a-no-md5.flac",
            "Beta",
            Some(&b"beta cover"[..]),
        ),
        ("b2.flac", "tone-a.flac", "Beta", None),
    ] {
        let path = copy_into(&library, relative, fixture_name);
        tag_album_file(&path, relative, album, &format!("{album} Band"), cover);
    }
    fs::write(library.join("Folder.jpg"), b"one sleeve for everything").unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");

    for prefer_folder in [true, false] {
        let index = open_index(&dir, &format!("local-{prefer_folder}.db"));
        let files = CountingFiles::new();
        let report = scan_preferring(&index, &root, &volumes, &files, prefer_folder);
        assert_eq!(report.added, 4);
        // The two Alpha files come first in name order: the folder still looked like
        // one album when they were read, and Beta took the image back from them.
        assert_eq!(
            art_at(&index, "a1.flac"),
            embedded(b"alpha cover"),
            "{prefer_folder}"
        );
        assert_eq!(
            art_at(&index, "a2.flac"),
            embedded(b"alpha cover"),
            "{prefer_folder}"
        );
        assert_eq!(
            art_at(&index, "b1.flac"),
            embedded(b"beta cover"),
            "{prefer_folder}"
        );
        assert_eq!(art_at(&index, "b2.flac"), (None, None), "{prefer_folder}");
        assert_eq!(index.counts().unwrap().art, 2, "the folder image is no row");

        files.calls.reset();
        let again = scan_preferring(&index, &root, &volumes, &files, prefer_folder);
        assert_eq!(again.unchanged, 4);
        assert_eq!(again.art_rechosen, 0);
        assert!(files.calls.audio().is_empty(), "{:?}", files.calls.audio());
        assert!(files.calls.images.borrow().is_empty());
    }
}

/// The setting reaches files that are already indexed: the next scan chooses their art
/// again without their size or time changing, and the scan after it opens nothing.
#[test]
fn turning_the_folder_image_setting_chooses_the_art_of_indexed_files_again() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.flac", "tone-a.flac"),
        ("Album/two.flac", "tone-b.flac"),
    ] {
        let path = copy_into(&library, relative, fixture_name);
        tag_album_file(&path, relative, "Gamma", "Gamma Band", Some(b"gamma cover"));
    }
    let image = b"the album's own sleeve";
    fs::write(library.join("Album/cover.jpg"), image).unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let files = CountingFiles::new();

    scan_preferring(&index, &root, &volumes, &files, false);
    for relative in ["Album/one.flac", "Album/two.flac"] {
        assert_eq!(art_at(&index, relative), embedded(b"gamma cover"));
    }

    // On: the folder image wins, so no audio file is opened for it.
    files.calls.reset();
    let on = scan_preferring(&index, &root, &volumes, &files, true);
    assert_eq!((on.unchanged, on.updated, on.art_rechosen), (2, 0, 2));
    assert!(files.calls.audio().is_empty(), "{:?}", files.calls.audio());
    for relative in ["Album/one.flac", "Album/two.flac"] {
        assert_eq!(art_at(&index, relative), from_folder(image));
    }
    assert_eq!(
        index.counts().unwrap().art,
        1,
        "the embedded cover's row went"
    );

    files.calls.reset();
    let steady = scan_preferring(&index, &root, &volumes, &files, true);
    assert_eq!(steady.art_rechosen, 0);
    assert!(files.calls.audio().is_empty());
    assert!(files.calls.images.borrow().is_empty());

    // Off again: each file's cover is read to find its embedded one.
    files.calls.reset();
    let off = scan_preferring(&index, &root, &volumes, &files, false);
    assert_eq!(off.art_rechosen, 2);
    assert_eq!(files.calls.tags.borrow().len(), 2);
    assert!(
        files.calls.keys.borrow().is_empty(),
        "no key is computed again"
    );
    for relative in ["Album/one.flac", "Album/two.flac"] {
        assert_eq!(art_at(&index, relative), embedded(b"gamma cover"));
    }

    // Only the setting differs in the record: the tags are not read again.
    writable(&index)
        .execute("UPDATE root_scan SET prefer_folder = 1", [])
        .unwrap();
    files.calls.reset();
    let flipped = scan_preferring(&index, &root, &volumes, &files, false);
    assert_eq!((flipped.art_rechosen, flipped.updated), (2, 0));
    files.calls.reset();
    let steady = scan_preferring(&index, &root, &volumes, &files, false);
    assert_eq!(steady.art_rechosen, 0);
    assert!(files.calls.audio().is_empty());
}

/// A newer tag reader (`tags::READER_VERSION`) reaches files that did not change: the
/// next scan reads their tags again, once, and each keeps its track without its audio
/// being read for a key. An index from before the record is treated the same way.
#[test]
fn an_older_tag_reader_has_every_file_read_again_once_keeping_its_track() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.flac", "tone-a.flac"),
        ("Album/two.mp3", "tone-b.mp3"),
    ] {
        copy_into(&library, relative, fixture_name);
    }
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let files = CountingFiles::new();
    scan_preferring(&index, &root, &volumes, &files, false);
    let tracks = ids(&index, "tracks");
    assert_eq!(tracks.len(), 2);

    for stale in [
        "UPDATE root_scan SET tag_reader = tag_reader - 1",
        "DELETE FROM root_scan",
    ] {
        writable(&index).execute(stale, []).unwrap();
        files.calls.reset();
        let report = scan_preferring(&index, &root, &volumes, &files, false);
        assert_eq!(
            (report.updated, report.unchanged, report.keyed),
            (2, 0, 0),
            "{stale}"
        );
        assert_eq!(files.calls.tags.borrow().len(), 2, "{stale}");
        assert!(
            files.calls.keys.borrow().is_empty(),
            "{stale}: no key is read"
        );
        assert_eq!(ids(&index, "tracks"), tracks, "{stale}: the same tracks");
        assert_eq!(index.counts().unwrap().indexing, 0, "{stale}");

        files.calls.reset();
        let again = scan_preferring(&index, &root, &volumes, &files, false);
        assert_eq!((again.updated, again.unchanged), (0, 2), "{stale}");
        assert!(files.calls.audio().is_empty(), "{stale}");
    }
}

/// A folder that held one album gets a second one: the file already indexed with the
/// folder image gets its embedded cover, though the file itself did not change.
#[test]
fn a_second_album_in_a_folder_takes_the_folder_image_from_the_files_already_there() {
    let dir = TempDir::new();
    let library = dir.library();
    let one = copy_into(&library, "Inbox/one.flac", "tone-a.flac");
    tag_album_file(&one, "one", "Delta", "Delta Band", Some(b"delta cover"));
    let image = b"delta's sleeve";
    fs::write(library.join("Inbox/cover.jpg"), image).unwrap();
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let files = CountingFiles::new();

    scan_preferring(&index, &root, &volumes, &files, true);
    assert_eq!(art_at(&index, "Inbox/one.flac"), from_folder(image));

    let two = copy_into(&library, "Inbox/two.flac", "tone-b.flac");
    tag_album_file(
        &two,
        "two",
        "Epsilon",
        "Epsilon Band",
        Some(b"epsilon cover"),
    );
    files.calls.reset();
    let report = scan_preferring(&index, &root, &volumes, &files, true);
    assert_eq!(
        (report.added, report.unchanged, report.art_rechosen),
        (1, 1, 1)
    );
    assert_eq!(art_at(&index, "Inbox/one.flac"), embedded(b"delta cover"));
    assert_eq!(art_at(&index, "Inbox/two.flac"), embedded(b"epsilon cover"));

    files.calls.reset();
    assert_eq!(
        scan_preferring(&index, &root, &volumes, &files, true).art_rechosen,
        0
    );
    assert!(files.calls.audio().is_empty());
}

// ---------------------------------------------------------------------------
// Cancelling, rebuilding, and the platform's filters
// ---------------------------------------------------------------------------

struct CancelOnFirstReport {
    cancelled: bool,
}

impl ScanObserver for CancelOnFirstReport {
    fn progress(&mut self, _progress: ScanProgress) {
        self.cancelled = true;
    }

    fn cancelled(&mut self) -> bool {
        self.cancelled
    }
}

#[test]
fn a_cancelled_scan_leaves_a_consistent_index_and_the_next_scan_finishes() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.mp3", "tone-a.mp3"),
        ("Album/two.wav", "tone-a.wav"),
        ("Album/three.mp3", "tone-b.mp3"),
        ("Album/four.wav", "tone-b.wav"),
    ] {
        copy_into(&library, relative, fixture_name);
    }
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    // Two files per burst, so the first report comes after the first burst.
    let options = ScanOptions {
        burst_size: 2,
        ..ScanOptions::default()
    };
    let mut observer = CancelOnFirstReport { cancelled: false };
    let first = scan(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &options,
        &mut observer,
    );
    assert!(first.cancelled);
    assert_eq!(first.added, 2);
    assert_eq!(first.keyed, 0, "mp3 and wav keys come in the key pass");
    let counts = index.counts().unwrap();
    assert_eq!(counts.locations, 2);
    assert_eq!(counts.indexing, 2);
    assert_eq!(counts.tracks, 0);

    let files = CountingFiles::new();
    let mut observer = NoopObserver;
    let second = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(
        second.added, 2,
        "the two files the cancelled scan never wrote"
    );
    assert_eq!(second.unchanged, 2, "the two it did write");
    assert_eq!(second.keyed, 4, "both halves are keyed");
    assert_eq!(second.removed, 0);
    assert_eq!(second.failed, 0, "{:?}", second.failures);
    let counts = index.counts().unwrap();
    assert_eq!(counts.locations, 4);
    assert_eq!(counts.tracks, 4);
    assert_eq!(counts.indexing, 0);
    assert_eq!(
        files.calls.tags.borrow().len(),
        4,
        "two new files and two whose earlier scan never keyed them"
    );
    assert_eq!(files.calls.keys.borrow().len(), 4);
}

#[test]
fn deleting_the_database_and_scanning_again_reproduces_every_id() {
    let dir = TempDir::new();
    let library = dir.library();
    for (relative, fixture_name) in [
        ("Album/one.flac", "tone-a.flac"),
        ("Album/two.mp3", "tone-b.mp3"),
        ("Hits/one.flac", "tone-a.flac"),
        ("Singles/three.ogg", "tone-a.ogg"),
    ] {
        copy_into(&library, relative, fixture_name);
    }
    // Two spellings of one album and a second artist, so the rebuild covers
    // the grouping keys too.
    let tags_file = library.join("Album/two.mp3");
    rewrite(&tags_file, |tag| {
        insert(tag, ItemKey::TrackTitle, "Two");
        insert(tag, ItemKey::TrackArtist, "Second Artist");
        insert(tag, ItemKey::AlbumTitle, "Album");
        insert(tag, ItemKey::AlbumArtist, "First Artist");
    });
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");

    let first = {
        let index = open_index(&dir, "local.db");
        let report = run_scan(&index, &root, &volumes);
        assert_eq!(report.added, 4);
        (
            ids(&index, "tracks"),
            ids(&index, "albums"),
            ids(&index, "artists"),
        )
    };
    assert_eq!(first.0.len(), 3, "two copies of one tone");
    assert!(!first.1.is_empty());
    assert!(!first.2.is_empty());

    for suffix in ["", "-wal", "-shm"] {
        let mut name = dir.database("local.db").into_os_string();
        name.push(suffix);
        let _ = fs::remove_file(PathBuf::from(name));
    }

    let second = {
        let index = open_index(&dir, "local.db");
        let report = run_scan(&index, &root, &volumes);
        assert_eq!(report.added, 4);
        assert_eq!(report.failed, 0, "{:?}", report.failures);
        (
            ids(&index, "tracks"),
            ids(&index, "albums"),
            ids(&index, "artists"),
        )
    };
    assert_eq!(first, second, "a rebuild reproduces every id");
}

#[cfg(unix)]
#[test]
fn a_hidden_file_is_not_part_of_the_library() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/visible.flac", "tone-a.flac");
    copy_into(&library, "Album/.hidden.flac", "tone-b.flac");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 1);
    assert_eq!(paths(&index, &root), ["Album/visible.flac"]);
}

#[cfg(windows)]
#[test]
fn a_hidden_or_system_file_is_not_part_of_the_library() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/visible.flac", "tone-a.flac");
    let hidden = copy_into(&library, "Album/hidden.flac", "tone-b.flac");
    let output = std::process::Command::new("cmd")
        .args(["/C", "attrib", "+h"])
        .arg(&hidden)
        .output()
        .expect("run attrib +h");
    assert!(
        output.status.success(),
        "attrib +h failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let system = copy_into(&library, "Album/system.wav", "tone-a.wav");
    let output = std::process::Command::new("cmd")
        .args(["/C", "attrib", "+s"])
        .arg(&system)
        .output()
        .expect("run attrib +s");
    assert!(output.status.success());

    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 1);
    assert_eq!(paths(&index, &root), ["Album/visible.flac"]);
}

#[cfg(windows)]
#[test]
fn a_junction_is_not_followed() {
    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/visible.flac", "tone-a.flac");
    let elsewhere = dir.path().join("Elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::copy(fixture("tone-b.flac"), elsewhere.join("outside.flac")).unwrap();
    let album_dir = library.join("Album");
    let link = album_dir.join("linked");
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&elsewhere)
        .output()
        .expect("run mklink /J");
    assert!(
        output.status.success(),
        "mklink /J failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 1, "{:?}", report.failures);
    assert_eq!(paths(&index, &root), ["Album/visible.flac"]);
    assert!(elsewhere.join("outside.flac").exists());

    fs::remove_dir(&link).expect("remove the junction");
}

#[cfg(unix)]
#[test]
fn a_directory_symlink_is_not_followed() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new();
    let library = dir.library();
    copy_into(&library, "Album/visible.flac", "tone-a.flac");
    let elsewhere = dir.path().join("Elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::copy(fixture("tone-b.flac"), elsewhere.join("outside.flac")).unwrap();
    symlink(&elsewhere, library.join("Album/linked")).unwrap();

    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    let report = run_scan(&index, &root, &volumes);
    assert_eq!(report.seen, 1);
    assert_eq!(paths(&index, &root), ["Album/visible.flac"]);
}

// ---------------------------------------------------------------------------
// Measurement (not a budget): 2,000 files, first scan and no-change rescan
// ---------------------------------------------------------------------------

/// The walk, tag reads, keys and index writes at 2,000 files, on this machine.
///
/// Run once with `cargo test -p oxitide-local --release -- --ignored --nocapture`.
/// Not a perf budget: the library is copies of short fixtures, most of which
/// share audio, so it times the pipeline and not a real album.
#[test]
#[ignore = "measurement, run with --release -- --ignored"]
fn measure_scan_of_two_thousand_files() {
    const FILES: usize = 2_000;
    const FOLDERS: usize = 100;

    let dir = TempDir::new();
    let library = dir.library();
    // 90 % FLAC with a free STREAMINFO key, 10 % MP3 whose key needs a full read.
    for file in 0..FILES {
        let folder = library.join(format!("Album {:03}", file % FOLDERS));
        fs::create_dir_all(&folder).expect("create an album folder");
        let (fixture_name, extension) = if file % 10 == 0 {
            let mp3 = ["tone-a.mp3", "tone-b.mp3"];
            (mp3[file % mp3.len()], "mp3")
        } else {
            let flac = ["tone-a.flac", "tone-b.flac", "tone-a-no-md5.flac"];
            (flac[file % flac.len()], "flac")
        };
        fs::copy(
            fixture(fixture_name),
            folder.join(format!("{file:04}.{extension}")),
        )
        .expect("copy the fixture");
    }

    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let start = Instant::now();
    let first = run_scan(&index, &root, &volumes);
    let first_time = start.elapsed();

    let start = Instant::now();
    let second = run_scan(&index, &root, &volumes);
    let second_time = start.elapsed();

    assert_eq!(first.seen, FILES as u64);
    assert_eq!(first.added, FILES as u64);
    assert_eq!(first.keyed, FILES as u64);
    assert_eq!(second.seen, FILES as u64);
    assert_eq!(second.unchanged, FILES as u64);
    assert_eq!(second.added, 0);
    assert_eq!(second.keyed, 0);

    println!(
        "first scan: {FILES} files in {first_time:?} = {:.0} files/s (tag pass {:?}, key pass {:?})",
        FILES as f64 / first_time.as_secs_f64(),
        first.tags_duration,
        first.keys_duration
    );
    println!(
        "no-change rescan: {FILES} files in {second_time:?} = {:.0} files/s (walk {:?})",
        FILES as f64 / second_time.as_secs_f64(),
        second.tags_duration
    );
}

// ---------------------------------------------------------------------------
// The added time (V2-D15, M6 T44)
// ---------------------------------------------------------------------------

/// When the filesystem says the file was created, in Unix seconds: its creation time,
/// else its modification time, the scanner's rule.
fn created_seconds(path: &Path) -> i64 {
    let metadata = fs::metadata(path).expect("read the file's metadata");
    let time = metadata
        .created()
        .or_else(|_| metadata.modified())
        .expect("a file time");
    index::mtime_nanos(time).div_euclid(1_000_000_000)
}

/// The added time of every track, by track id.
fn added_times(index: &Index) -> BTreeMap<String, i64> {
    oxitide_local::mixes::read(index)
        .expect("read the mix rows")
        .into_iter()
        .map(|row| (row.track, row.added_at))
        .collect()
}

/// A writable connection beside the index's own, for the rows only an old build wrote.
fn writable(index: &Index) -> Connection {
    Connection::open(index.path()).expect("open the index for writing")
}

#[test]
fn a_scan_sets_the_added_time_from_the_creation_time_and_a_rescan_never_changes_it() {
    let dir = TempDir::new();
    let library = dir.library();
    let one = copy_into(&library, "Album/one.flac", "tone-a.flac");
    let two = copy_into(&library, "Album/two.mp3", "tone-a.mp3");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");

    let first = run_scan(&index, &root, &volumes);
    assert_eq!(first.added, 2);
    let first_times = added_times(&index);
    assert_eq!(first_times.len(), 2);
    let flac = track_id_at(&index, "Album/one.flac").expect("keyed");
    let mp3 = track_id_at(&index, "Album/two.mp3").expect("keyed");
    assert_eq!(first_times[&flac], created_seconds(&one));
    assert_eq!(first_times[&mp3], created_seconds(&two));

    // A no-change rescan: the same values, and no file opened.
    let files = CountingFiles::new();
    let mut observer = NoopObserver;
    let second = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(second.unchanged, 2);
    assert!(files.calls.audio().is_empty(), "{:?}", files.calls.audio());
    assert_eq!(added_times(&index), first_times);

    // The file is rewritten (a retag, as the tag editor does): new size and modification
    // time, probably a new creation time, and the same added time.
    rewrite(&one, |tag| {
        insert(tag, ItemKey::TrackTitle, "Retitled");
        insert(tag, ItemKey::TrackArtist, "Someone");
    });
    let third = run_scan(&index, &root, &volumes);
    assert_eq!(third.updated, 1, "{third:?}");
    assert_eq!(added_times(&index), first_times);
}

#[test]
fn a_row_from_before_the_added_time_is_filled_by_the_next_scan_without_opening_a_file() {
    let dir = TempDir::new();
    let library = dir.library();
    let one = copy_into(&library, "Album/one.flac", "tone-a.flac");
    let two = copy_into(&library, "Album/two.mp3", "tone-a.mp3");
    let volumes = FakeVolumes::new(dir.path().to_path_buf());
    let root = volumes.root("Music");
    let index = open_index(&dir, "local.db");
    run_scan(&index, &root, &volumes);

    // What a version 2 database looks like after it migrated: nothing filled.
    writable(&index)
        .execute_batch("UPDATE locations SET added_at = NULL; DELETE FROM track_added;")
        .expect("empty the added times");
    let flac = track_id_at(&index, "Album/one.flac").expect("keyed");
    let mp3 = track_id_at(&index, "Album/two.mp3").expect("keyed");
    let meanwhile = added_times(&index);
    assert_eq!(
        meanwhile[&flac],
        {
            let metadata = fs::metadata(&one).unwrap();
            index::mtime_nanos(metadata.modified().unwrap()).div_euclid(1_000_000_000)
        },
        "the modification time stands in until a scan fills the row"
    );

    let files = CountingFiles::new();
    let mut observer = NoopObserver;
    let report = scan_with_files(
        &index,
        std::slice::from_ref(&root),
        &volumes,
        &ScanOptions::default(),
        &mut observer,
        &files,
    );
    assert_eq!(report.unchanged, 2);
    assert_eq!((report.added, report.updated, report.keyed), (0, 0, 0));
    assert!(files.calls.audio().is_empty(), "{:?}", files.calls.audio());
    let filled = added_times(&index);
    assert_eq!(filled[&flac], created_seconds(&one));
    assert_eq!(filled[&mp3], created_seconds(&two));

    // And once filled, a rescan leaves them alone.
    run_scan(&index, &root, &volumes);
    assert_eq!(added_times(&index), filled);
}

/// A file that moves keeps the earliest time of its audio. The FLAC is keyed in the
/// walk; the MP3 is keyed in the key pass, after the old path was removed and its track
/// pruned. Both keep the original time even though the file at the new path is newer.
#[test]
fn a_moved_file_keeps_the_added_time_of_its_audio() {
    for (old, new, fixture_name) in [
        ("Old/one.flac", "New/one.flac", "tone-a.flac"),
        ("Old/one.mp3", "New/one.mp3", "tone-a.mp3"),
    ] {
        let dir = TempDir::new();
        let library = dir.library();
        copy_into(&library, old, fixture_name);
        let volumes = FakeVolumes::new(dir.path().to_path_buf());
        let root = volumes.root("Music");
        let index = open_index(&dir, "local.db");
        run_scan(&index, &root, &volumes);
        let track = track_id_at(&index, old).expect("keyed");

        // The first sighting was long ago.
        writable(&index)
            .execute_batch(
                "UPDATE locations SET added_at = 1000; UPDATE track_added SET added_at = 1000;",
            )
            .expect("backdate the file");
        assert_eq!(added_times(&index)[&track], 1000);

        // The move is a copy and a delete (another volume): the new file is created now.
        let target = copy_into(&library, new, fixture_name);
        fs::remove_file(library.join(old)).expect("remove the old file");
        let report = run_scan(&index, &root, &volumes);
        assert_eq!((report.added, report.removed), (1, 1), "{old}: {report:?}");
        assert_eq!(report.failed, 0, "{:?}", report.failures);

        assert_eq!(track_id_at(&index, new).as_deref(), Some(track.as_str()));
        assert!(created_seconds(&target) > 1000);
        assert_eq!(added_times(&index)[&track], 1000, "{old}");
    }
}
