//! `local.db`: the file-level SQLite helpers (`db`) and the Local index
//! (`index`).
//!
//! The point of the index tests is the identity guarantee of V2-D6 / V2-D29:
//! every id comes from the file content or a normalised grouping key, so a
//! move, a rename and a tag edit keep a track's id, and deleting the database
//! and replaying the same inputs reproduces the same track, album and artist
//! ids (V2-D31).
//!
//! Everything runs on temp directories; no audio file is needed, because the
//! write path takes `tags::FileTags` values handed to it by the scanner.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use oxitide_core::{AlbumRef, ArtRef, ArtistRef, AudioFormat, ReplayGain, TrackRef};
use oxitide_local::audio_key::AudioKey;
use oxitide_local::db::{self, Database, Migration, OpenOutcome, Synchronous, Writer};
use oxitide_local::index::{
    self, mtime_nanos, ArtOrigin, ArtistRole, Counts, ForgetReport, Index, KeyedLocation,
    LocationArt, LocationKey, NewLocation, OpenStatus,
};
use oxitide_local::tags::{self, FileTags};
use oxitide_local::volume::{LibraryRoot, VolumeId};
use rusqlite::{Connection, OpenFlags};

/// A scratch directory that does not outlive the test. No `tempfile` crate:
/// the set of dependencies is deliberately small.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-index-{}-{}",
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

    fn database(&self) -> PathBuf {
        self.path.join("local.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn volume_id() -> VolumeId {
    VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-000000000001}")
}

fn root(path_in_volume: &str) -> LibraryRoot {
    LibraryRoot {
        volume: volume_id(),
        path_in_volume: path_in_volume.to_owned(),
        label: None,
    }
}

fn location_key(root: &LibraryRoot, relative_path: &str) -> LocationKey {
    LocationKey {
        root: root.clone(),
        relative_path: relative_path.to_owned(),
    }
}

fn format() -> AudioFormat {
    AudioFormat {
        codec: Some("flac".to_owned()),
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        bitrate_kbps: None,
    }
}

fn tags(title: &str, artist: &str, album: &str) -> FileTags {
    FileTags {
        title: Some(title.to_owned()),
        artist: Some(artist.to_owned()),
        artists: vec![artist.to_owned()],
        album: Some(album.to_owned()),
        album_artist: Some(artist.to_owned()),
        track_number: Some(1),
        track_total: Some(1),
        disc_number: Some(1),
        disc_total: Some(1),
        year: Some(2020),
        genres: vec!["Rock".to_owned()],
        replay_gain: ReplayGain {
            track_gain_db: Some(-6.5),
            track_peak: Some(0.98),
            album_gain_db: Some(-6.0),
            album_peak: Some(0.99),
        },
        explicit: Some(false),
        has_lyrics: false,
        compilation: false,
        musicbrainz_artist_ids: Vec::new(),
        musicbrainz_album_artist_id: None,
        format: format(),
        duration: Duration::from_millis(191_000),
        has_front_cover: false,
    }
}

fn file(root: &LibraryRoot, relative_path: &str, file_tags: FileTags) -> NewLocation {
    NewLocation {
        location: location_key(root, relative_path),
        size: 1_000,
        mtime: 1_000_000,
        tags: file_tags,
        art: None,
    }
}

fn with_art(mut file: NewLocation, art: &ArtRef, origin: ArtOrigin) -> NewLocation {
    file.art = Some(LocationArt {
        art: art.clone(),
        origin,
        size: 4,
    });
    file
}

fn keyed(
    root: &LibraryRoot,
    relative_path: &str,
    key: AudioKey,
    file_tags: FileTags,
) -> KeyedLocation {
    KeyedLocation {
        location: location_key(root, relative_path),
        key,
        tags: file_tags,
    }
}

/// A deterministic audio key: the same byte means the same audio.
fn audio(byte: u8) -> AudioKey {
    AudioKey::Packets(u128::from(byte))
}

/// The album ref the index derives for a file: the folder part of its path is
/// the grouping key when it has no album artist.
fn album_of(file_tags: &FileTags, relative_path: &str) -> AlbumRef {
    let folder = relative_path
        .rsplit_once('/')
        .map_or("", |(folder, _file)| folder);
    tags::album_ref(&file_tags.album_key(folder).expect("an album key"))
}

// ---------------------------------------------------------------------------
// db: open outcomes, migrations, rename helpers and the writer actor
// ---------------------------------------------------------------------------

const TEST_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE a (x INTEGER NOT NULL);",
    },
    Migration {
        version: 2,
        sql: "INSERT INTO a VALUES (2);",
    },
];

fn test_database(path: &Path) -> Database {
    Database::new(path, TEST_MIGRATIONS, Synchronous::Normal)
}

fn spawn_ready(database: &Database) -> Writer {
    match Writer::spawn(database.clone()).expect("spawn the writer") {
        OpenOutcome::Ready(writer) => writer,
        other => panic!("expected a ready database, got {other:?}"),
    }
}

fn user_version(writer: &Writer) -> i64 {
    writer
        .submit(|connection| connection.pragma_query_value(None, "user_version", |row| row.get(0)))
        .expect("read user_version")
}

#[test]
fn each_migration_runs_once_and_in_order() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    let database = test_database(&path);

    let writer = spawn_ready(&database);
    assert_eq!(user_version(&writer), 2);
    let rows: i64 = writer
        .submit(|connection| connection.query_row("SELECT count(*) FROM a", [], |row| row.get(0)))
        .expect("count rows");
    assert_eq!(rows, 1);
    drop(writer);

    // Reopening at version 2 runs no migration: the v2 insert is not repeated.
    let writer = spawn_ready(&database);
    assert_eq!(user_version(&writer), 2);
    let rows: i64 = writer
        .submit(|connection| connection.query_row("SELECT count(*) FROM a", [], |row| row.get(0)))
        .expect("count rows");
    assert_eq!(rows, 1);
}

#[test]
fn a_failing_migration_changes_nothing() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    const BROKEN: &[Migration] = &[
        Migration {
            version: 1,
            sql: "CREATE TABLE a (x INTEGER NOT NULL);",
        },
        Migration {
            version: 2,
            sql: "CREATE TABLE b (y TEXT);
                  INSERT INTO b VALUES ('rolled back');
                  INSERT INTO missing_table VALUES (1);",
        },
    ];
    let error = Writer::spawn(Database::new(&path, BROKEN, Synchronous::Normal))
        .expect_err("the second migration must fail");
    assert!(matches!(error, db::Error::Sqlite(_)), "{error:?}");

    // The file is still at version 1 and the failed migration left no table.
    let writer = spawn_ready(&Database::new(&path, &BROKEN[..1], Synchronous::Normal));
    assert_eq!(user_version(&writer), 1);
    let tables: i64 = writer
        .submit(|connection| {
            connection.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'b'",
                [],
                |row| row.get(0),
            )
        })
        .expect("count tables");
    assert_eq!(tables, 0);
}

#[test]
fn migrations_must_be_ordered_and_versioned_from_one() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    const UNORDERED: &[Migration] = &[
        Migration {
            version: 2,
            sql: "CREATE TABLE b (y TEXT);",
        },
        Migration {
            version: 1,
            sql: "CREATE TABLE a (x INTEGER);",
        },
    ];
    let error = Writer::spawn(Database::new(&path, UNORDERED, Synchronous::Normal))
        .expect_err("unordered migrations are rejected");
    assert!(matches!(error, db::Error::Migrations), "{error:?}");

    const FROM_ZERO: &[Migration] = &[Migration {
        version: 0,
        sql: "CREATE TABLE a (x INTEGER);",
    }];
    let error = Writer::spawn(Database::new(&path, FROM_ZERO, Synchronous::Normal))
        .expect_err("version 0 is not a migration");
    assert!(matches!(error, db::Error::Migrations), "{error:?}");
}

#[test]
fn a_newer_schema_is_reported_and_left_untouched() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    {
        let connection = Connection::open(&path).unwrap();
        connection.pragma_update(None, "user_version", 999).unwrap();
    }
    let outcome = Writer::spawn(test_database(&path)).expect("open");
    match outcome {
        OpenOutcome::Newer { found, supported } => {
            assert_eq!(found, 999);
            assert_eq!(supported, 2);
        }
        other => panic!("expected Newer, got {other:?}"),
    }
    let connection = Connection::open(&path).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 999);
}

#[test]
fn a_garbage_file_is_reported_as_corrupt_and_left_untouched() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    let garbage = vec![0x42_u8; 4096];
    fs::write(&path, &garbage).unwrap();

    match Writer::spawn(test_database(&path)).expect("open") {
        OpenOutcome::Corrupt { reason } => assert!(reason.contains("not a database"), "{reason}"),
        other => panic!("expected Corrupt, got {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), garbage);
}

#[test]
fn a_truncated_file_is_reported_as_corrupt() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    const BIG: &[Migration] = &[Migration {
        version: 1,
        sql: "CREATE TABLE big (x BLOB);
              INSERT INTO big
              SELECT randomblob(4000)
              FROM (WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50)
                    SELECT i FROM n);",
    }];
    let writer = match Writer::spawn(Database::new(&path, BIG, Synchronous::Normal)).unwrap() {
        OpenOutcome::Ready(writer) => writer,
        other => panic!("expected Ready, got {other:?}"),
    };
    drop(writer);

    let bytes = fs::read(&path).unwrap();
    assert!(bytes.len() > 4096, "the database must span pages");
    fs::write(&path, &bytes[..4096]).unwrap();

    match Writer::spawn(Database::new(&path, BIG, Synchronous::Normal)).expect("open") {
        OpenOutcome::Corrupt { reason } => {
            assert!(!reason.is_empty());
        }
        other => panic!("expected Corrupt, got {other:?}"),
    }
}

#[test]
fn a_failed_write_is_reported_and_a_panicking_job_does_not_kill_the_writer() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    let writer = spawn_ready(&test_database(&path));

    let error = writer
        .submit(|connection| {
            connection.execute("INSERT INTO no_such_table VALUES (1)", [])?;
            Ok(())
        })
        .expect_err("an invalid statement fails");
    assert!(matches!(error, db::Error::Sqlite(_)), "{error:?}");

    let error = writer
        .submit(|_| -> rusqlite::Result<()> { panic!("job exploded") })
        .expect_err("a panicking job is reported");
    match error {
        db::Error::Panicked(message) => assert!(message.contains("job exploded"), "{message}"),
        other => panic!("expected Panicked, got {other:?}"),
    }

    // One job's panic is not the writer's end.
    let value: i64 = writer
        .submit(|connection| connection.query_row("SELECT 1", [], |row| row.get(0)))
        .expect("the writer still answers");
    assert_eq!(value, 1);
}

#[test]
fn concurrent_writes_are_serialised_on_one_thread() {
    let dir = TempDir::new();
    let path = dir.path().join("test.db");
    let writer = Arc::new(spawn_ready(&test_database(&path)));

    let mut handles = Vec::new();
    for thread_id in 0_i64..8 {
        let writer = Arc::clone(&writer);
        handles.push(thread::spawn(move || {
            for row in 0..16 {
                writer
                    .submit(move |connection| {
                        connection
                            .execute("INSERT INTO a (x) VALUES (?1)", [thread_id * 100 + row])?;
                        Ok(())
                    })
                    .expect("a concurrent write");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("join a writer");
    }

    let rows: i64 = writer
        .submit(|connection| connection.query_row("SELECT count(*) FROM a", [], |row| row.get(0)))
        .expect("count rows");
    assert_eq!(rows, 1 + 8 * 16);
}

#[test]
fn renaming_a_file_aside_moves_its_sidecars_and_never_overwrites() {
    let dir = TempDir::new();
    let path = dir.path().join("local.db");
    fs::write(&path, b"main").unwrap();
    fs::write(dir.path().join("local.db-wal"), b"wal").unwrap();
    fs::write(dir.path().join("local.db-shm"), b"shm").unwrap();

    let first = db::rename_newer(&path, 7).unwrap();
    assert_eq!(first, dir.path().join("local.db.newer-v7"));
    assert_eq!(fs::read(&first).unwrap(), b"main");
    assert_eq!(
        fs::read(dir.path().join("local.db.newer-v7-wal")).unwrap(),
        b"wal"
    );
    assert_eq!(
        fs::read(dir.path().join("local.db.newer-v7-shm")).unwrap(),
        b"shm"
    );
    assert!(!path.exists());
    assert!(!dir.path().join("local.db-wal").exists());

    fs::write(&path, b"second").unwrap();
    let second = db::rename_newer(&path, 7).unwrap();
    assert_eq!(second, dir.path().join("local.db.newer-v7-1"));
    assert_eq!(fs::read(&first).unwrap(), b"main");
}

#[test]
fn a_corrupt_file_is_named_with_a_utc_stamp() {
    let dir = TempDir::new();
    let path = dir.path().join("local.db");
    fs::write(&path, b"junk").unwrap();

    let renamed = db::rename_corrupt(&path).unwrap();
    let name = renamed.file_name().unwrap().to_str().unwrap();
    let stamp = name
        .strip_prefix("local.db.corrupt-")
        .unwrap_or_else(|| panic!("unexpected name {name}"));
    // YYYYMMDDTHHMMSSZ
    assert_eq!(stamp.len(), 16, "{stamp}");
    assert_eq!(&stamp[8..9], "T", "{stamp}");
    assert_eq!(&stamp[15..16], "Z", "{stamp}");
    assert!(
        stamp
            .char_indices()
            .all(|(index, character)| index == 8 || index == 15 || character.is_ascii_digit()),
        "{stamp}"
    );
    assert_eq!(fs::read(&renamed).unwrap(), b"junk");
    assert!(!path.exists());
}

// ---------------------------------------------------------------------------
// index: identity, locations, availability and the rebuild guarantee
// ---------------------------------------------------------------------------

fn open_index(dir: &TempDir) -> Index {
    let opened = Index::open(dir.database()).expect("open the index");
    assert_eq!(opened.status, OpenStatus::Ready);
    opened.index
}

#[test]
fn the_index_can_be_shared_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Index>();
}

/// Searches the FTS table through its own read-only connection: the index has
/// no search API yet (T8 keeps it a table other tasks can query).
fn search_titles(index: &Index, query: &str) -> Vec<String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(index.path(), flags).expect("open read-only");
    let mut statement = connection
        .prepare("SELECT title FROM locations_fts WHERE locations_fts MATCH ?1 ORDER BY rowid")
        .expect("prepare the search");
    statement
        .query_map([query], |row| row.get(0))
        .expect("run the search")
        .collect::<rusqlite::Result<Vec<String>>>()
        .expect("read the matches")
}

#[test]
fn moving_renaming_and_retagging_keep_the_track_id() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let audio = audio(7);

    let original = tags("One", "Artist", "Album");
    index
        .add_location(file(&root, "a/one.flac", original.clone()))
        .unwrap();
    let track = index
        .attach_audio_key(keyed(&root, "a/one.flac", audio, original))
        .unwrap();

    // A tag edit at the same path changes the location's fields, not its track.
    let edited = tags("One (Remastered)", "Artist", "Album");
    index
        .add_location(NewLocation {
            size: 2_000,
            mtime: 2_000_000,
            ..file(&root, "a/one.flac", edited.clone())
        })
        .unwrap();
    let same = index
        .attach_audio_key(keyed(&root, "a/one.flac", audio, edited.clone()))
        .unwrap();
    assert_eq!(same, track);
    let read = index.track(&track).unwrap().expect("the track");
    assert_eq!(read.locations.len(), 1);
    assert_eq!(read.locations[0].title.as_deref(), Some("One (Remastered)"));
    assert_eq!(read.locations[0].size, 2_000);

    // A rename is a new location with the same audio.
    assert!(index
        .remove_location(location_key(&root, "a/one.flac"))
        .unwrap());
    index
        .add_location(file(&root, "b/renamed.flac", edited.clone()))
        .unwrap();
    let renamed = index
        .attach_audio_key(keyed(&root, "b/renamed.flac", audio, edited.clone()))
        .unwrap();
    assert_eq!(renamed, track);

    // A move plus a tag edit is still the same audio and the same id.
    let moved = tags("One (Live)", "Artist", "Album");
    assert!(index
        .remove_location(location_key(&root, "b/renamed.flac"))
        .unwrap());
    index
        .add_location(file(&root, "c/live/one.flac", moved.clone()))
        .unwrap();
    let moved_id = index
        .attach_audio_key(keyed(&root, "c/live/one.flac", audio, moved))
        .unwrap();
    assert_eq!(moved_id, track);
    assert!(index.track(&track).unwrap().is_some());
}

#[test]
fn the_same_audio_in_two_files_is_one_track_with_two_locations() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let audio = audio(9);

    let album = tags("Song", "Artist", "Album");
    let compilation = FileTags {
        title: Some("Song (Compilation Edit)".to_owned()),
        album: Some("Hits".to_owned()),
        album_artist: Some("Various Artists".to_owned()),
        track_number: Some(4),
        compilation: true,
        ..tags("Song", "Artist", "Hits")
    };

    index
        .add_location(file(&root, "album/song.flac", album.clone()))
        .unwrap();
    let track = index
        .attach_audio_key(keyed(&root, "album/song.flac", audio, album.clone()))
        .unwrap();
    index
        .add_location(file(&root, "hits/song.flac", compilation.clone()))
        .unwrap();
    let same = index
        .attach_audio_key(keyed(&root, "hits/song.flac", audio, compilation.clone()))
        .unwrap();
    assert_eq!(same, track);

    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 1);
    assert_eq!(counts.locations, 2);
    assert_eq!(counts.albums, 2);

    let read = index.track(&track).unwrap().expect("the track");
    assert_eq!(read.locations.len(), 2);
    assert!(read.locations[0].primary, "the first attached location");
    assert_eq!(read.locations[0].title.as_deref(), Some("Song"));
    assert_eq!(
        read.locations[1].title.as_deref(),
        Some("Song (Compilation Edit)")
    );
    assert_eq!(read.locations[1].track_number, Some(4));
    assert_eq!(
        read.locations[1].album,
        Some(album_of(&compilation, "hits/song.flac"))
    );
    assert_ne!(read.locations[0].album, read.locations[1].album);
}

#[test]
fn the_same_audio_is_listed_under_both_albums() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let audio = audio(11);

    let album = tags("Song", "Artist", "Album");
    let compilation = FileTags {
        title: Some("Song on the compilation".to_owned()),
        album: Some("Hits".to_owned()),
        album_artist: Some("Various Artists".to_owned()),
        compilation: true,
        ..tags("Song", "Artist", "Hits")
    };
    index
        .add_location(file(&root, "album/song.flac", album.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&root, "album/song.flac", audio, album.clone()))
        .unwrap();
    index
        .add_location(file(&root, "hits/song.flac", compilation.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&root, "hits/song.flac", audio, compilation.clone()))
        .unwrap();

    let on_album = index
        .album_locations(&album_of(&album, "album/song.flac"))
        .unwrap();
    assert_eq!(on_album.len(), 1);
    assert_eq!(on_album[0].title.as_deref(), Some("Song"));
    assert_eq!(on_album[0].relative_path, "album/song.flac");

    let on_compilation = index
        .album_locations(&album_of(&compilation, "hits/song.flac"))
        .unwrap();
    assert_eq!(on_compilation.len(), 1);
    assert_eq!(
        on_compilation[0].title.as_deref(),
        Some("Song on the compilation")
    );
    assert_eq!(on_compilation[0].relative_path, "hits/song.flac");
}

#[test]
fn an_indexing_location_has_no_track_and_no_ref() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let location = location_key(&root, "a/thing.flac");
    let file_tags = tags("Thing", "Artist", "Album");

    index
        .add_location(file(&root, "a/thing.flac", file_tags.clone()))
        .unwrap();

    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 0);
    assert_eq!(counts.locations, 1);
    assert_eq!(counts.indexing, 1);
    assert_eq!(counts.location_artists, 2, "track artist and album artist");
    assert_eq!(
        counts.artists, 1,
        "credits exist while the file is indexing"
    );
    assert_eq!(counts.search, 1, "a row is searchable while indexing");

    let existing = index
        .unchanged(&location, 1_000, 1_000_000)
        .unwrap()
        .expect("the location is indexed");
    assert_eq!(existing.track, None);
    assert!(existing.available);
    let album = album_of(&file_tags, "a/thing.flac");
    let on_album = index.album_locations(&album).unwrap();
    assert_eq!(on_album.len(), 1);
    assert_eq!(on_album[0].track, None, "an indexing location has no ref");

    let track = index
        .attach_audio_key(keyed(&root, "a/thing.flac", audio(3), file_tags))
        .unwrap();
    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 1);
    assert_eq!(counts.indexing, 0);
    assert_eq!(counts.artists, 1);
    assert_eq!(counts.location_artists, 2);
    assert_eq!(
        index.album_locations(&album).unwrap()[0].track,
        Some(track.clone())
    );
    assert_eq!(
        index
            .unchanged(&location, 1_000, 1_000_000)
            .unwrap()
            .expect("still indexed")
            .track,
        Some(track)
    );
}

#[test]
fn the_unchanged_check_uses_size_and_mtime() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let location = location_key(&root, "a/one.flac");
    let audio = audio(4);
    let file_tags = tags("One", "Artist", "Album");
    index
        .add_location(file(&root, "a/one.flac", file_tags.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&root, "a/one.flac", audio, file_tags))
        .unwrap();

    assert!(index
        .unchanged(&location, 1_000, 1_000_000)
        .unwrap()
        .is_some());
    assert!(
        index
            .unchanged(&location, 1_001, 1_000_000)
            .unwrap()
            .is_none(),
        "a different size is a changed file"
    );
    assert!(
        index
            .unchanged(&location, 1_000, 1_000_001)
            .unwrap()
            .is_none(),
        "a different mtime is a changed file"
    );
    assert!(index
        .unchanged(&location_key(&root, "missing.flac"), 1_000, 1_000_000)
        .unwrap()
        .is_none());
}

#[test]
fn an_unavailable_root_hides_nothing_and_comes_back() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let usb = root("Music/USB");
    let disk = root("Music/Disk");

    let one = tags("One", "Artist", "USB Album");
    let two = tags("Two", "Artist", "USB Album");
    let other = tags("Other", "Artist", "Disk Album");
    index
        .add_location(file(&usb, "one.flac", one.clone()))
        .unwrap();
    let on_usb = index
        .attach_audio_key(keyed(&usb, "one.flac", audio(21), one))
        .unwrap();
    index
        .add_location(file(&usb, "two.flac", two.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "two.flac", audio(22), two))
        .unwrap();
    index
        .add_location(file(&disk, "other.flac", other.clone()))
        .unwrap();
    let on_disk = index
        .attach_audio_key(keyed(&disk, "other.flac", audio(23), other))
        .unwrap();

    let before = index.counts().unwrap();
    assert_eq!(index.set_root_available(&usb, false).unwrap(), 2);
    assert_eq!(
        index.counts().unwrap(),
        before,
        "an absent volume deletes nothing"
    );

    // The track is still there; its primary location is shown as unavailable.
    let read = index.track(&on_usb).unwrap().expect("the track");
    assert_eq!(read.locations.len(), 1);
    assert!(!read.locations[0].available);
    assert!(
        index
            .track(&on_disk)
            .unwrap()
            .expect("the other volume is untouched")
            .locations[0]
            .available
    );

    assert_eq!(index.set_root_available(&usb, true).unwrap(), 2);
    assert!(index.track(&on_usb).unwrap().expect("the track").locations[0].available);
}

#[test]
fn forget_missing_removes_only_unavailable_locations_and_empty_tracks() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let usb = root("Music/USB");
    let disk = root("Music/Disk");

    let shared = tags("Shared", "Artist", "Album");
    let gone = tags("Gone", "Solo Artist", "Gone Album");
    index
        .add_location(file(&usb, "shared.flac", shared.clone()))
        .unwrap();
    let shared_track = index
        .attach_audio_key(keyed(&usb, "shared.flac", audio(31), shared.clone()))
        .unwrap();
    index
        .add_location(file(&usb, "gone.flac", gone.clone()))
        .unwrap();
    let gone_track = index
        .attach_audio_key(keyed(&usb, "gone.flac", audio(32), gone))
        .unwrap();
    // The same audio also lives on the internal disk.
    index
        .add_location(file(&disk, "backup/shared.flac", shared.clone()))
        .unwrap();
    assert_eq!(
        index
            .attach_audio_key(keyed(&disk, "backup/shared.flac", audio(31), shared))
            .unwrap(),
        shared_track
    );

    assert_eq!(index.set_root_available(&usb, false).unwrap(), 2);
    let report = index.forget_missing().unwrap();
    assert_eq!(
        report,
        ForgetReport {
            locations: 2,
            tracks: 1
        }
    );

    let counts = index.counts().unwrap();
    assert_eq!(counts.locations, 1, "the disk copy stays");
    assert_eq!(counts.tracks, 1);
    assert_eq!(counts.albums, 1, "the gone file's album is an orphan");
    assert_eq!(counts.artists, 1, "the gone file's artist is an orphan");
    assert_eq!(
        counts.location_artists, 2,
        "the surviving location keeps its two credits"
    );
    assert!(index.track(&shared_track).unwrap().is_some());
    assert!(index.track(&gone_track).unwrap().is_none());
    let location = &index.track(&shared_track).unwrap().unwrap().locations[0];
    assert_eq!(location.root, disk);
    assert_eq!(location.relative_path, "backup/shared.flac");
    assert!(location.primary, "the surviving copy becomes primary");
}

#[test]
fn album_locations_play_in_disc_and_track_order() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");

    let mut inputs = Vec::new();
    for (number, disc, title) in [
        (3, 1, "Three"),
        (1, 2, "Four"),
        (1, 1, "One"),
        (2, 1, "Two"),
    ] {
        let mut file_tags = tags(title, "Artist", "Album");
        file_tags.track_number = Some(number);
        file_tags.disc_number = Some(disc);
        inputs.push((format!("{disc}-{number}.flac"), file_tags));
    }
    for (path, file_tags) in &inputs {
        index
            .add_location(file(&root, path, file_tags.clone()))
            .unwrap();
        index
            .attach_audio_key(keyed(
                &root,
                path,
                audio(path.len() as u8),
                file_tags.clone(),
            ))
            .unwrap();
    }

    let album = album_of(&inputs[0].1, &inputs[0].0);
    let titles: Vec<String> = index
        .album_locations(&album)
        .unwrap()
        .into_iter()
        .map(|location| location.title.unwrap_or_default())
        .collect();
    assert_eq!(titles, ["One", "Two", "Three", "Four"]);
}

#[test]
fn a_match_finds_a_location_and_follows_its_updates() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let location = location_key(&root, "a/song.flac");

    index
        .add_location(file(
            &root,
            "a/song.flac",
            tags("Blue Monday", "New Order", "Power"),
        ))
        .unwrap();
    assert_eq!(search_titles(&index, "monday"), ["Blue Monday"]);

    // A tag edit rewrites the location's search row.
    index
        .add_location(file(
            &root,
            "a/song.flac",
            tags("Blue Tuesday", "New Order", "Power"),
        ))
        .unwrap();
    assert!(search_titles(&index, "monday").is_empty());
    assert_eq!(search_titles(&index, "tuesday"), ["Blue Tuesday"]);

    // A removed location takes its search row with it.
    assert!(index.remove_location(location).unwrap());
    assert!(search_titles(&index, "tuesday").is_empty());
    assert_eq!(index.counts().unwrap().search, 0);
}

#[test]
fn a_burst_is_one_transaction_and_keeps_every_row() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");

    let mut locations = Vec::new();
    let mut keys = Vec::new();
    for index in 0..8_u8 {
        let file_tags = tags(&format!("Track {index}"), "Artist", "Album");
        let path = format!("a/{index}.flac");
        locations.push(file(&root, &path, file_tags.clone()));
        keys.push(keyed(&root, &path, audio(index), file_tags));
    }
    index.add_locations(locations).unwrap();
    assert_eq!(index.counts().unwrap().indexing, 8);
    let tracks = index.attach_audio_keys(keys).unwrap();
    assert_eq!(tracks.len(), 8);
    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 8);
    assert_eq!(counts.locations, 8);
    assert_eq!(counts.indexing, 0);
    assert_eq!(counts.albums, 1);
    assert_eq!(counts.artists, 1, "one artist row is shared");
    assert_eq!(
        counts.location_artists, 16,
        "artist and album artist per file"
    );
    assert_eq!(counts.search, 8);
}

#[test]
fn a_missing_location_rolls_the_whole_attach_burst_back() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let one = tags("One", "Artist", "Album");
    let two = tags("Two", "Artist", "Album");
    index
        .add_location(file(&root, "a/one.flac", one.clone()))
        .unwrap();
    index
        .add_location(file(&root, "a/two.flac", two.clone()))
        .unwrap();

    let error = index
        .attach_audio_keys(vec![
            keyed(&root, "a/one.flac", audio(51), one),
            keyed(&root, "a/missing.flac", audio(52), two),
        ])
        .unwrap_err();
    assert!(
        matches!(error, index::Error::UnknownLocation(_)),
        "{error:?}"
    );
    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 0, "the first half must not land");
    assert_eq!(counts.indexing, 2);
}

#[test]
fn a_location_keeps_its_format_replay_gain_genres_and_art() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let art = tags::art_ref(b"an image");
    let mut file_tags = tags("Song", "Artist", "Album");
    file_tags.genres = vec!["Rock".to_owned(), "Pop".to_owned()];
    file_tags.format = AudioFormat {
        codec: Some("mp3".to_owned()),
        sample_rate: Some(48_000),
        bit_depth: None,
        channels: Some(2),
        bitrate_kbps: Some(320),
    };
    index
        .add_location(NewLocation {
            art: Some(LocationArt {
                art: art.clone(),
                origin: ArtOrigin::Embedded,
                size: 8,
            }),
            ..file(&root, "a/song.mp3", file_tags.clone())
        })
        .unwrap();
    let track = index
        .attach_audio_key(keyed(&root, "a/song.mp3", audio(41), file_tags))
        .unwrap();

    let read = index.track(&track).unwrap().expect("the track");
    assert_eq!(read.format.codec.as_deref(), Some("mp3"));
    assert_eq!(read.format.bitrate_kbps, Some(320));
    assert_eq!(read.duration, Duration::from_millis(191_000));
    let location = &read.locations[0];
    assert_eq!(location.genres, ["Rock", "Pop"]);
    assert_eq!(location.art, Some(art));
    assert_eq!(location.art_origin, Some(ArtOrigin::Embedded));
    assert_eq!(location.replay_gain.track_gain_db, Some(-6.5));
    assert_eq!(location.explicit, Some(false));
    assert_eq!(location.album_title.as_deref(), Some("Album"));
    assert!(!location.compilation);
    assert_eq!(index.counts().unwrap().art, 1);
}

#[test]
fn an_unknown_location_cannot_be_attached_and_paths_are_relative() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let file_tags = tags("Song", "Artist", "Album");

    let error = index
        .attach_audio_key(keyed(&root, "missing.flac", audio(1), file_tags.clone()))
        .unwrap_err();
    assert!(
        matches!(error, index::Error::UnknownLocation(_)),
        "{error:?}"
    );

    for bad in [
        "",
        "/absolute.flac",
        "../climb.flac",
        "a//b.flac",
        "a/./b.flac",
    ] {
        let error = index
            .add_location(file(&root, bad, file_tags.clone()))
            .unwrap_err();
        assert!(
            matches!(error, index::Error::InvalidPath(_)),
            "{bad}: {error:?}"
        );
    }
}

#[test]
fn mtimes_are_nanoseconds_around_the_epoch() {
    assert_eq!(mtime_nanos(UNIX_EPOCH), 0);
    assert_eq!(
        mtime_nanos(UNIX_EPOCH + Duration::from_secs(1)),
        1_000_000_000
    );
    assert_eq!(
        mtime_nanos(UNIX_EPOCH - Duration::from_secs(1)),
        -1_000_000_000
    );
}

#[test]
fn a_newer_index_is_renamed_aside_and_rebuilt() {
    let dir = TempDir::new();
    let path = dir.database();
    {
        let connection = Connection::open(&path).unwrap();
        connection.pragma_update(None, "user_version", 7).unwrap();
    }

    let opened = Index::open(&path).expect("open");
    match &opened.status {
        OpenStatus::RebuiltNewer {
            found,
            supported,
            renamed_to,
        } => {
            // The build's latest schema version: the cover index is migration 2, the
            // added time migration 3, the analysis failures migration 4, the roots' scan
            // rules migration 5, the looked-up pictures migration 6.
            assert_eq!((*found, *supported), (7, 6));
            assert_eq!(
                renamed_to.file_name().unwrap().to_str().unwrap(),
                "local.db.newer-v7"
            );
            assert!(renamed_to.exists(), "the newer file is kept");
        }
        other => panic!("unexpected status {other:?}"),
    }
    assert_eq!(opened.index.counts().unwrap(), Counts::default());
    // The rebuilt file accepts writes immediately.
    opened
        .index
        .add_location(file(&root("Music"), "a/one.flac", tags("One", "A", "B")))
        .unwrap();
}

#[test]
fn a_damaged_index_is_renamed_aside_and_rebuilt() {
    let dir = TempDir::new();
    let path = dir.database();
    let garbage = vec![0x5a_u8; 4096];
    fs::write(&path, &garbage).unwrap();

    let opened = Index::open(&path).expect("open");
    match &opened.status {
        OpenStatus::RebuiltCorrupt { reason, renamed_to } => {
            assert!(reason.contains("not a database"), "{reason}");
            assert!(
                renamed_to.exists(),
                "the damaged file is kept, never deleted"
            );
            assert_eq!(fs::read(renamed_to).unwrap(), garbage);
        }
        other => panic!("unexpected status {other:?}"),
    }
    assert_eq!(opened.index.counts().unwrap(), Counts::default());
    assert!(opened.index.track(&audio(1).track_ref()).unwrap().is_none());
}

#[test]
fn a_truncated_index_is_renamed_aside_and_rebuilt() {
    let dir = TempDir::new();
    let path = dir.database();
    let index = open_index(&dir);
    for number in 0..40 {
        let file_tags = tags(
            &format!("Track {number} with a long enough title to fill pages"),
            "Artist",
            "Album",
        );
        index
            .add_location(file(&root("Music"), &format!("a/{number}.flac"), file_tags))
            .unwrap();
    }
    drop(index);

    let bytes = fs::read(&path).unwrap();
    assert!(bytes.len() > 4096, "the index must span pages");
    fs::write(&path, &bytes[..4096]).unwrap();

    let opened = Index::open(&path).expect("open");
    match &opened.status {
        OpenStatus::RebuiltCorrupt { reason, renamed_to } => {
            assert!(!reason.is_empty());
            assert!(
                renamed_to
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("local.db.corrupt-"),
                "{renamed_to:?}"
            );
            assert_eq!(fs::read(renamed_to).unwrap().len(), 4096);
        }
        other => panic!("unexpected status {other:?}"),
    }
    assert_eq!(opened.index.counts().unwrap(), Counts::default());
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    tracks: Vec<TrackRef>,
    albums: Vec<AlbumRef>,
    artists: Vec<ArtistRef>,
    counts: Counts,
}

/// The scanner's inputs, replayed identically against any index file.
fn replay(index: &Index) -> Snapshot {
    let root = root("Music");
    let compilation = FileTags {
        album: Some("Hits".to_owned()),
        album_artist: Some("Various Artists".to_owned()),
        compilation: true,
        ..tags("One", "Artist A", "Hits")
    };
    let inputs = [
        ("Album/one.flac", tags("One", "Artist A", "Album"), audio(1)),
        ("Album/two.flac", tags("Two", "Artist B", "Album"), audio(2)),
        ("Hits/one.flac", compilation, audio(1)),
    ];

    let mut tracks = Vec::new();
    let mut albums = Vec::new();
    for (path, file_tags, key) in inputs {
        index
            .add_location(file(&root, path, file_tags.clone()))
            .unwrap();
        tracks.push(
            index
                .attach_audio_key(keyed(&root, path, key, file_tags.clone()))
                .unwrap(),
        );
        albums.push(album_of(&file_tags, path));
    }
    let mut artists = Vec::new();
    for track in &tracks {
        artists.extend(index.track_artists(track).unwrap());
    }
    Snapshot {
        tracks,
        albums,
        artists,
        counts: index.counts().unwrap(),
    }
}

#[test]
fn deleting_the_database_and_replaying_the_inputs_reproduces_every_id() {
    let dir = TempDir::new();
    let path = dir.database();
    let first = {
        let index = open_index(&dir);
        replay(&index)
    };

    fs::remove_file(&path).expect("delete local.db");
    for sidecar in ["-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(sidecar);
        let _ = fs::remove_file(PathBuf::from(name));
    }

    let second = {
        let opened = Index::open(&path).expect("reopen");
        assert_eq!(opened.status, OpenStatus::Ready, "a fresh index");
        replay(&opened.index)
    };

    assert_eq!(first, second);
    assert_eq!(second.tracks.len(), 3);
    assert_eq!(second.albums.len(), 3);
    assert_eq!(second.artists.len(), 3);
    assert!(second.counts.tracks > 0);
}

#[test]
fn the_folder_part_of_the_path_is_the_album_key_without_an_album_artist() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let usb = root("Music/USB");
    let disk = LibraryRoot {
        volume: VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-000000000002}"),
        path_in_volume: "Elsewhere".to_owned(),
        label: None,
    };
    let mut untitled = tags("Song", "Artist", "Untitled");
    untitled.album_artist = None;
    untitled.musicbrainz_album_artist_id = None;

    // The same folder under two different volumes and roots is one album.
    index
        .add_location(file(&usb, "Album/one.flac", untitled.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "Album/one.flac", audio(61), untitled.clone()))
        .unwrap();
    index
        .add_location(file(&disk, "Album/one.flac", untitled.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "Album/one.flac", audio(62), untitled.clone()))
        .unwrap();
    let album = tags::album_ref(&untitled.album_key("Album").unwrap());
    assert_eq!(index.counts().unwrap().albums, 1);
    assert_eq!(index.album_locations(&album).unwrap().len(), 2);

    // A different folder with the same album title is another album.
    index
        .add_location(file(&usb, "Other/one.flac", untitled.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "Other/one.flac", audio(63), untitled.clone()))
        .unwrap();
    let other = tags::album_ref(&untitled.album_key("Other").unwrap());
    assert_ne!(album, other);
    assert_eq!(index.counts().unwrap().albums, 2);
    assert_eq!(index.album_locations(&other).unwrap().len(), 1);

    // A file directly in the root uses the empty folder.
    index
        .add_location(file(&usb, "root.flac", untitled.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "root.flac", audio(64), untitled.clone()))
        .unwrap();
    let at_root = tags::album_ref(&untitled.album_key("").unwrap());
    assert_eq!(index.album_locations(&at_root).unwrap().len(), 1);
    assert_eq!(index.counts().unwrap().albums, 3);
}

#[test]
fn a_location_credits_track_and_album_artists() {
    let dir = TempDir::new();
    let index = open_index(&dir);
    let root = root("Music");
    let mut file_tags = tags("Song", "First Artist", "Album");
    file_tags.artist = Some("First Artist; Second Artist".to_owned());
    file_tags.artists = vec!["First Artist".to_owned(), "Second Artist".to_owned()];
    file_tags.album_artist = Some("Album Artist".to_owned());
    index
        .add_location(file(&root, "a/song.flac", file_tags.clone()))
        .unwrap();
    let track = index
        .attach_audio_key(keyed(&root, "a/song.flac", audio(71), file_tags))
        .unwrap();

    let location = location_key(&root, "a/song.flac");
    let first = tags::artist_ref(&tags::artist_key("First Artist", None).unwrap());
    let second = tags::artist_ref(&tags::artist_key("Second Artist", None).unwrap());
    let album_artist = tags::artist_ref(&tags::artist_key("Album Artist", None).unwrap());
    assert_eq!(
        index
            .location_artists(&location, ArtistRole::Artist)
            .unwrap(),
        [first.clone(), second.clone()]
    );
    assert_eq!(
        index
            .location_artists(&location, ArtistRole::AlbumArtist)
            .unwrap(),
        [album_artist]
    );
    assert_eq!(
        index.track_artists(&track).unwrap(),
        [first, second],
        "track_artists is the primary location's artist credits"
    );
    assert_eq!(index.counts().unwrap().location_artists, 3);
}

/// Opens the database a second time, read-only, to compare whole tables.
fn read_only(index: &Index) -> Connection {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(index.path(), flags).expect("open the index read-only")
}

fn dump(connection: &Connection, sql: &str, columns: usize) -> Vec<Vec<String>> {
    let mut statement = connection.prepare(sql).expect("prepare the dump");
    let rows = statement
        .query_map([], |row| {
            let mut values = Vec::with_capacity(columns);
            for column in 0..columns {
                values.push(display_value(row.get_ref(column)?));
            }
            Ok(values)
        })
        .expect("run the dump");
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .expect("read the dump")
}

fn display_value(value: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => "NULL".to_owned(),
        ValueRef::Integer(value) => value.to_string(),
        ValueRef::Real(value) => value.to_string(),
        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        ValueRef::Blob(bytes) => format!("blob:{}", bytes.len()),
    }
}

/// Every table, with `locations.id` projected away (and the primary location
/// projected as its `(volume, root, path)` key), so two databases built in
/// different orders can be compared.
fn every_table(index: &Index) -> Vec<(&'static str, Vec<Vec<String>>)> {
    let connection = read_only(index);
    vec![
        (
            "tracks",
            dump(
                &connection,
                "SELECT id, codec, sample_rate, bit_depth, channels, bitrate_kbps,
                        duration_ms,
                        COALESCE((SELECT volume_id || '/' || root_path || '/' ||
                                         relative_path
                                  FROM locations WHERE id = tracks.primary_location), '')
                 FROM tracks ORDER BY id",
                8,
            ),
        ),
        (
            "locations",
            dump(
                &connection,
                "SELECT volume_id, root_path, relative_path, track_id, size, mtime,
                        available, title, artist, album_id, album_title,
                        album_artist, compilation, track_number, track_total,
                        disc_number, disc_total, year, genre, replay_gain_track_db,
                        replay_gain_track_peak, replay_gain_album_db,
                        replay_gain_album_peak, explicit, has_lyrics, art_id,
                        art_origin
                 FROM locations ORDER BY volume_id, root_path, relative_path",
                27,
            ),
        ),
        (
            "albums",
            dump(
                &connection,
                "SELECT id, title, album_artist, compilation FROM albums ORDER BY id",
                4,
            ),
        ),
        (
            "artists",
            dump(&connection, "SELECT id, name FROM artists ORDER BY id", 2),
        ),
        (
            "art",
            dump(
                &connection,
                "SELECT id, origin, size FROM art ORDER BY id",
                3,
            ),
        ),
        (
            "location_artists",
            dump(
                &connection,
                "SELECT l.volume_id, l.root_path, l.relative_path,
                        la.volume_id, la.root_path, la.relative_path,
                        la.artist_id, la.role, la.position, la.name
                 FROM location_artists la
                 JOIN locations l ON l.id = la.location_id
                 ORDER BY 1, 2, 3, 4, 5, 6, 7, 8",
                10,
            ),
        ),
        (
            "analysis",
            dump(
                &connection,
                "SELECT track_id, version, features FROM analysis ORDER BY track_id",
                3,
            ),
        ),
        (
            "search",
            dump(
                &connection,
                "SELECT l.volume_id, l.root_path, l.relative_path,
                        f.title, f.artists, f.album
                 FROM locations_fts f
                 JOIN locations l ON l.id = f.rowid
                 ORDER BY 1, 2, 3",
                6,
            ),
        ),
    ]
}

#[test]
fn the_incremental_state_equals_a_rebuild() {
    let dir_a = TempDir::new();
    let index = open_index(&dir_a);
    let usb = root("Music/USB");
    let disk = LibraryRoot {
        volume: VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-000000000002}"),
        path_in_volume: "Music/Disk".to_owned(),
        label: None,
    };
    let cover_one = tags::art_ref(b"cover one");
    let cover_two = tags::art_ref(b"cover two");
    let cover_folder = tags::art_ref(b"cover folder");

    let one_usb = tags("One", "Artist A", "Alpha");
    let two_usb = tags("Two", "Artist A", "Alpha");
    let one_disk = tags("One", "Artist B", "Beta");
    let three_disk = tags("Three", "Artist D", "Delta");
    let four_disk = tags("Four", "Artist D", "Delta");
    // The same artist and album with another spelling: the display summary must
    // come from the lowest location, not from the first one written.
    let one_other = FileTags {
        compilation: true,
        ..tags("One", "artist b", "beta")
    };

    // An initial scan of six files, with three copies of one track.
    index
        .add_location(with_art(
            file(&usb, "a/one.flac", one_usb.clone()),
            &cover_one,
            ArtOrigin::Embedded,
        ))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "a/one.flac", audio(1), one_usb))
        .unwrap();
    index
        .add_location(file(&usb, "a/two.flac", two_usb.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "a/two.flac", audio(2), two_usb))
        .unwrap();
    index
        .add_location(with_art(
            file(&disk, "b/one.flac", one_disk.clone()),
            &cover_folder,
            ArtOrigin::Folder,
        ))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "b/one.flac", audio(1), one_disk.clone()))
        .unwrap();
    index
        .add_location(with_art(
            file(&disk, "b/three.flac", three_disk.clone()),
            &cover_two,
            ArtOrigin::Embedded,
        ))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "b/three.flac", audio(4), three_disk.clone()))
        .unwrap();
    index
        .add_location(file(&disk, "b/four.flac", four_disk.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "b/four.flac", audio(5), four_disk))
        .unwrap();
    index
        .add_location(with_art(
            file(&disk, "c/five.flac", one_other.clone()),
            &cover_folder,
            ArtOrigin::Embedded,
        ))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "c/five.flac", audio(1), one_other.clone()))
        .unwrap();

    // Retag one file to another album, another artist and another cover.
    let gamma = tags("One (Gamma)", "Artist C", "Gamma");
    index
        .add_location(with_art(
            file(&usb, "a/one.flac", gamma.clone()),
            &cover_two,
            ArtOrigin::Embedded,
        ))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "a/one.flac", audio(1), gamma))
        .unwrap();

    // Re-encode one file: a new audio key and new tags at the same path.
    assert!(index
        .remove_location(location_key(&usb, "a/two.flac"))
        .unwrap());
    let reencoded = tags("Two (v2)", "Artist E", "Epsilon");
    index
        .add_location(file(&usb, "a/two.flac", reencoded.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&usb, "a/two.flac", audio(22), reencoded))
        .unwrap();

    // Add a file and remove it again: its album, artist and track are orphans.
    let temporary = tags("Seven", "Artist Z", "Zeta");
    index
        .add_location(file(&disk, "d/seven.flac", temporary.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "d/seven.flac", audio(7), temporary))
        .unwrap();
    assert!(index
        .remove_location(location_key(&disk, "d/seven.flac"))
        .unwrap());

    // Retag another file so its old album and artist are orphaned by the
    // write itself, with no removal involved.
    let eta = tags("Eight", "Artist H", "Eta");
    index
        .add_location(file(&disk, "e/eight.flac", eta.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "e/eight.flac", audio(8), eta))
        .unwrap();
    let theta = tags("Eight (Theta)", "Artist I", "Theta");
    index
        .add_location(file(&disk, "e/eight.flac", theta.clone()))
        .unwrap();
    index
        .attach_audio_key(keyed(&disk, "e/eight.flac", audio(8), theta))
        .unwrap();

    // Remove one copy; its album and artist still have another location.
    assert!(index
        .remove_location(location_key(&disk, "b/four.flac"))
        .unwrap());

    // The USB drive goes away and the user forgets its files.
    assert_eq!(index.set_root_available(&usb, false).unwrap(), 2);
    assert_eq!(
        index.forget_missing().unwrap(),
        ForgetReport {
            locations: 2,
            tracks: 1
        }
    );

    // A fresh database receives only the final state of the three surviving
    // files, in a different order from the one they were first scanned in.
    let dir_b = TempDir::new();
    let rebuilt = open_index(&dir_b);
    let final_files = [
        (
            with_art(
                file(&disk, "c/five.flac", one_other),
                &cover_folder,
                ArtOrigin::Embedded,
            ),
            audio(1),
        ),
        (
            with_art(
                file(&disk, "b/three.flac", three_disk),
                &cover_two,
                ArtOrigin::Embedded,
            ),
            audio(4),
        ),
        (
            with_art(
                file(&disk, "b/one.flac", one_disk),
                &cover_folder,
                ArtOrigin::Folder,
            ),
            audio(1),
        ),
        (
            file(
                &disk,
                "e/eight.flac",
                tags("Eight (Theta)", "Artist I", "Theta"),
            ),
            audio(8),
        ),
    ];
    for (file, key) in final_files {
        let path = file.location.relative_path.clone();
        let file_tags = file.tags.clone();
        rebuilt.add_location(file).unwrap();
        rebuilt
            .attach_audio_key(keyed(&disk, &path, key, file_tags))
            .unwrap();
    }

    let counts = index.counts().unwrap();
    assert_eq!(counts.tracks, 3);
    assert_eq!(counts.locations, 4);
    assert_eq!(
        counts.albums, 3,
        "Beta, Delta and Theta only; Eta is an orphan"
    );
    assert_eq!(
        counts.artists, 3,
        "Artist B, Artist D and Artist I only; H is an orphan"
    );
    assert_eq!(counts.location_artists, 8);
    assert_eq!(counts.art, 2, "the folder cover and cover two only");
    assert_eq!(counts.search, 4);
    assert_eq!(rebuilt.counts().unwrap(), counts);

    let edited = every_table(&index);
    let replayed = every_table(&rebuilt);
    assert_eq!(edited.len(), replayed.len());
    for ((name, edited_rows), (rebuilt_name, replayed_rows)) in edited.iter().zip(&replayed) {
        assert_eq!(name, rebuilt_name);
        assert_eq!(edited_rows, replayed_rows, "table {name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_index_inside_a_runtime_closes_the_database() {
    let dir = TempDir::new();
    let path = dir.database();
    let index = open_index(&dir);
    index
        .add_location(file(&root("Music"), "a/one.flac", tags("One", "A", "B")))
        .unwrap();
    drop(index);

    // Windows refuses to rename a file while a database handle is still open,
    // so this only succeeds once the writer thread and the reader are closed.
    // On Linux the rename succeeds either way and the test checks the drop did
    // not panic or hang.
    fs::rename(&path, dir.path().join("moved.db")).expect("every database handle is closed");
}
