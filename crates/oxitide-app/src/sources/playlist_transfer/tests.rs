//! The import and export logic against a real library, a real index and real audio
//! fixtures in temp folders. The dialogs answer with a fixed choice; nothing here
//! opens a window, touches the app's data folders or the network.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxitide_audio::queue::QueueItem;
use oxitide_core::{PlaylistRef, TrackRef};
use oxitide_local::audio_key::audio_key;
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::db::rusqlite::{Connection, OpenFlags};
use oxitide_local::index::{Index, KeyedLocation, LocationKey, NewLocation, OpenStatus};
use oxitide_local::tags::FileTags;
use oxitide_local::volume::{LibraryRoot, VolumeKind};

use super::*;
use crate::library::favorites::testing::Fixture;
use crate::sources::local::testing::{drive, folder, FakeLookup, USB};
use crate::sources::local::LocalLibrary;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../oxitide-local/tests/fixtures"
);

/// The dialogs' answers, and what they were asked.
#[derive(Default)]
struct Chosen {
    open: Option<PathBuf>,
    save: Option<PathBuf>,
    asked: Mutex<Vec<String>>,
}

impl PlaylistFiles for Chosen {
    fn pick_open(&self) -> Picked<'_> {
        self.asked.lock().unwrap().push("open".to_owned());
        Box::pin(std::future::ready(self.open.clone()))
    }

    fn pick_save(&self, file_name: &str) -> Picked<'_> {
        self.asked.lock().unwrap().push(file_name.to_owned());
        Box::pin(std::future::ready(self.save.clone()))
    }
}

/// A library (`library.db`), a Local source with one folder `Music` on a mounted
/// volume, and a temp folder for playlist files. The source's `local.db` is real.
struct World {
    fixture: Fixture,
    dir: PathBuf,
    mount: PathBuf,
    lookup: Arc<FakeLookup>,
    source: Arc<LocalSource>,
    index: Arc<Index>,
    events: Mutex<Vec<Option<String>>>,
}

impl World {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oxitide-m3u8-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mount = dir.join("mount");
        fs::create_dir_all(mount.join("Music")).unwrap();
        fs::create_dir_all(dir.join("lists")).unwrap();
        let lookup = FakeLookup::with(vec![drive(
            USB,
            mount.to_str().unwrap(),
            VolumeKind::Internal,
        )]);
        let source = Arc::new(LocalSource::new(lookup.clone()));
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let catalog = LocalCatalog::new(
            Arc::clone(&index),
            lookup.clone(),
            vec![folder(USB, "Music")],
        )
        .unwrap();
        source.attach(LocalLibrary { catalog }, OpenStatus::Ready);
        Self {
            fixture: Fixture::new(name),
            dir,
            mount,
            lookup,
            source,
            index,
            events: Mutex::new(Vec::new()),
        }
    }

    fn root(&self) -> LibraryRoot {
        folder(USB, "Music")
    }

    /// Indexes `Music/<relative>` as the audio of fixture `name`, keyed by the file's
    /// real audio key. Does not create the file.
    fn index_as(&self, relative: &str, name: &str, title: &str, artist: &str) -> TrackRef {
        let key = audio_key(&Path::new(FIXTURES).join(name)).unwrap();
        let tags = FileTags {
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            artists: vec![artist.to_owned()],
            album: Some("Tones".to_owned()),
            duration: Duration::from_secs(3),
            ..FileTags::default()
        };
        let location = LocationKey {
            root: self.root(),
            relative_path: relative.to_owned(),
        };
        self.index
            .add_location(NewLocation {
                location: location.clone(),
                size: 1,
                mtime: 1,
                tags: tags.clone(),
                art: None,
            })
            .unwrap();
        self.index
            .attach_audio_key(KeyedLocation {
                location,
                key,
                tags,
            })
            .unwrap()
    }

    /// Copies fixture `name` to `at` (below the temp folder).
    fn copy_fixture(&self, name: &str, at: &Path) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::copy(Path::new(FIXTURES).join(name), at).unwrap();
    }

    /// `Music/<relative>` on disk, as the audio of fixture `name`, indexed.
    fn put(&self, relative: &str, name: &str, title: &str, artist: &str) -> TrackRef {
        self.copy_fixture(name, &self.mount.join("Music").join(relative));
        self.index_as(relative, name, title, artist)
    }

    fn notify(&self, id: Option<&PlaylistRef>) {
        self.events
            .lock()
            .unwrap()
            .push(id.map(|id| id.as_str().to_owned()));
    }

    fn events(&self) -> Vec<Option<String>> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn import(&self, files: &Chosen) -> Result<Option<ImportReportDto>, String> {
        self.import_with(files, &self.fixture.layout())
    }

    fn import_with(
        &self,
        files: &Chosen,
        layout: &Layout,
    ) -> Result<Option<ImportReportDto>, String> {
        let notify = |id: Option<&PlaylistRef>| self.notify(id);
        let store = self.fixture.store();
        self.fixture
            .run(import(&self.source, &store, layout, &notify, files))
    }

    fn export(&self, files: &Chosen, id: &PlaylistRef) -> Result<Option<ExportReportDto>, String> {
        let store = self.fixture.store();
        self.fixture
            .run(export(Some(Arc::clone(&self.source)), &store, files, id))
    }

    fn create(&self, name: &str, items: Vec<QueueItem>) -> PlaylistDto {
        let notify = |id: Option<&PlaylistRef>| self.notify(id);
        let store = self.fixture.store();
        let made = self
            .fixture
            .run(playlists::create(&store, &notify, name, "", items))
            .unwrap();
        self.events();
        made
    }

    fn playlists(&self) -> Vec<PlaylistDto> {
        self.fixture
            .run(playlists::list(&self.fixture.store()))
            .unwrap()
    }

    fn entries(&self, id: &PlaylistRef) -> Vec<EntryDto> {
        let detail = self
            .fixture
            .run(playlists::get(
                &self.fixture.store(),
                id,
                Page {
                    offset: 0,
                    limit: 100,
                },
            ))
            .unwrap();
        detail.entries.items
    }

    fn sets(&self) -> Vec<String> {
        let backups = self.fixture.layout().backups;
        match fs::read_dir(backups) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn item(track: &TrackRef, title: &str, artist: &str) -> QueueItem {
    QueueItem {
        track_id: track.clone(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        album: String::new(),
        duration_secs: 3,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

fn tidal_item() -> QueueItem {
    item(&TrackRef::tidal(77), "Streamed", "Someone")
}

fn text_of(path: &Path) -> String {
    String::from_utf8(fs::read(path).unwrap()).unwrap()
}

// ---- export ----

#[test]
fn a_mixed_playlist_is_exported_with_paths_and_comments_and_no_temp_file() {
    let world = World::new("export-mixed");
    let kept = world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let gone = world.put("gone.flac", "tone-b.flac", "Tone B", "Artist B");
    fs::remove_file(world.mount.join("Music").join("gone.flac")).unwrap();
    let unknown = TrackRef::parse("local:p0000000000000000000000000").unwrap();
    let playlist = world.create(
        "AC/DC: Live\nnow",
        vec![
            item(&kept, "Tone A", "Artist A"),
            tidal_item(),
            item(&gone, "Tone B", "Artist B"),
            item(&unknown, "Lost", "Nobody"),
            item(&kept, "Tone A", "Artist A"),
        ],
    );
    let out = world.dir.join("out");
    fs::create_dir_all(&out).unwrap();
    let target = out.join("mix.m3u8");
    let files = Chosen {
        save: Some(target.clone()),
        ..Chosen::default()
    };

    let report = world.export(&files, &playlist.id).unwrap().unwrap();

    assert_eq!(
        *files.asked.lock().unwrap(),
        ["AC_DC_ Live_now.m3u8"],
        "the suggested name holds nothing a file name cannot"
    );
    assert_eq!(
        report,
        ExportReportDto {
            file_name: "mix.m3u8".to_owned(),
            files: 2,
            comments: 3
        }
    );
    let bytes = fs::read(&target).unwrap();
    assert!(!bytes.starts_with(b"\xEF\xBB\xBF"), "no byte order mark");
    let path = world
        .mount
        .join("Music")
        .join("a.flac")
        .display()
        .to_string();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        format!(
            "#EXTM3U\n#PLAYLIST:AC/DC: Live now\n#EXTINF:3,Artist A - Tone A\n{path}\n\
             # Someone - Streamed (TIDAL track, no file)\n\
             # Artist B - Tone B (the file was not found)\n\
             # Nobody - Lost (not in the library)\n\
             #EXTINF:3,Artist A - Tone A\n{path}\n"
        )
    );
    let left: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["mix.m3u8"], "the temp file is gone");

    // The same playlist with its drive away: the local entries say so.
    world.lookup.detach(USB);
    let away = world.dir.join("out").join("away.m3u8");
    let files = Chosen {
        save: Some(away.clone()),
        ..Chosen::default()
    };
    let report = world.export(&files, &playlist.id).unwrap().unwrap();
    assert_eq!((report.files, report.comments), (0, 5));
    let text = text_of(&away);
    assert!(
        text.contains("# Artist A - Tone A (its drive was not connected)\n"),
        "{text}"
    );
}

#[test]
fn a_cancelled_export_writes_nothing_and_an_unknown_playlist_opens_no_dialog() {
    let world = World::new("export-cancel");
    let kept = world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let playlist = world.create("p", vec![item(&kept, "Tone A", "Artist A")]);
    let cancelled = Chosen::default();
    assert_eq!(world.export(&cancelled, &playlist.id).unwrap(), None);
    assert_eq!(cancelled.asked.lock().unwrap().len(), 1);

    let missing = PlaylistRef::parse("oxitide:11111111-1111-4111-8111-111111111111").unwrap();
    let error = world.export(&cancelled, &missing).unwrap_err();
    assert!(error.contains("no such playlist"), "{error}");
    assert_eq!(cancelled.asked.lock().unwrap().len(), 1, "no second dialog");
    let tidal = PlaylistRef::parse("tidal:660f113b-e63f-4c2b-a021-33350ca6948b").unwrap();
    assert!(world.export(&cancelled, &tidal).is_err());
}

#[test]
fn an_export_to_a_folder_that_is_not_there_fails_without_a_path_in_the_message() {
    let world = World::new("export-fail");
    let kept = world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let playlist = world.create("p", vec![item(&kept, "Tone A", "Artist A")]);
    let target = world.dir.join("nowhere").join("x.m3u8");
    let files = Chosen {
        save: Some(target.clone()),
        ..Chosen::default()
    };
    let error = world.export(&files, &playlist.id).unwrap_err();
    assert!(error.contains("could not be written"), "{error}");
    assert!(!error.contains("nowhere"), "{error}");
}

#[test]
fn a_long_playlist_is_exported_whole() {
    let world = World::new("export-long");
    let kept = world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let items: Vec<QueueItem> = (0..2500)
        .map(|_| item(&kept, "Tone A", "Artist A"))
        .collect();
    let playlist = world.create("long", items);
    let target = world.dir.join("long.m3u8");
    let files = Chosen {
        save: Some(target.clone()),
        ..Chosen::default()
    };
    let report = world.export(&files, &playlist.id).unwrap().unwrap();
    assert_eq!(
        (report.files, report.comments),
        (2500, 0),
        "past the read page"
    );
}

// ---- import ----

/// The URL of an absolute path, as a playlist writer spells it.
fn file_url(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

#[test]
fn an_import_finds_files_by_location_and_by_audio_key_and_reports_the_rest() {
    let world = World::new("import-mixed");
    let a = world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    // Tone B is indexed in the library folder, but its file now lives outside it.
    let b = world.index_as("b.flac", "tone-b.flac", "Tone B", "Artist B");
    let moved = world.mount.join("Elsewhere").join("renamed.flac");
    world.copy_fixture("tone-b.flac", &moved);
    // A file that is not in the library at all.
    let stranger = world.dir.join("stranger.mp3");
    fs::copy(Path::new(FIXTURES).join("tone-a.mp3"), &stranger).unwrap();

    let absolute = world.mount.join("Music").join("a.flac");
    let list = world.dir.join("lists").join("mix.m3u8");
    let text = format!(
        "\u{FEFF}#EXTM3U\r\n#PLAYLIST:Imported mix\r\n#EXTINF:3,Artist A - Tone A\r\n../mount/Music/a.flac\r\n\
         # a note\r\n{}\r\n{}\r\nhttp://example.com/x.mp3\r\n#EXTINF:5,Where is it\r\nmissing/none.flac\r\n{}\r\n{}\r\n",
        absolute.display(),
        file_url(&absolute),
        moved.display(),
        stranger.display(),
    );
    fs::write(&list, text).unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };

    let report = world.import(&files).unwrap().unwrap();

    let playlist = report.playlist.expect("a playlist was made");
    assert_eq!(playlist.name, "Imported mix");
    assert_eq!((report.added, report.total), (4, 7));
    assert_eq!(playlist.count, 4);
    let entries = world.entries(&playlist.id);
    let refs: Vec<&TrackRef> = entries.iter().map(|entry| &entry.track).collect();
    assert_eq!(
        refs,
        [&a, &a, &a, &b],
        "relative, absolute, URL, then the moved file"
    );
    assert_eq!(entries[0].snapshot.title, "Tone A");
    assert_eq!(entries[0].snapshot.artist, "Artist A");
    assert_eq!(entries[0].snapshot.album, "Tones");
    assert_eq!(entries[3].snapshot.title, "Tone B");
    assert_eq!(entries[3].snapshot.duration_secs, 3);
    assert!(!entries[0].snapshot.autoplay);

    assert_eq!(
        report.misses,
        [
            ImportMissDto {
                line: 8,
                label: None,
                text: "http://example.com/x.mp3".to_owned(),
                reason: "remote"
            },
            ImportMissDto {
                line: 10,
                label: Some("Where is it".to_owned()),
                text: "missing/none.flac".to_owned(),
                reason: "not_found"
            },
            ImportMissDto {
                line: 12,
                label: None,
                text: stranger.display().to_string(),
                reason: "not_in_library"
            },
        ]
    );
    assert_eq!(world.events(), [Some(playlist.id.as_str().to_owned())]);
}

#[test]
fn the_backup_is_taken_before_the_playlist_is_created() {
    let world = World::new("import-backup");
    world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let list = world.dir.join("lists").join("one.m3u8");
    fs::write(&list, "../mount/Music/a.flac\n").unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };
    // The library is not touched before the import.
    assert!(world.playlists().is_empty());

    let report = world.import(&files).unwrap().unwrap();
    assert_eq!(
        report.playlist.as_ref().unwrap().name,
        "one",
        "the file's stem"
    );

    let sets = world.sets();
    assert_eq!(sets.len(), 1, "{sets:?}");
    assert!(sets[0].ends_with("-m3u-import"), "{sets:?}");
    let copy = world
        .fixture
        .layout()
        .backups
        .join(&sets[0])
        .join("library.db");
    let connection = Connection::open_with_flags(
        &copy,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();
    let playlists: i64 = connection
        .query_row("SELECT COUNT(*) FROM playlists", [], |row| row.get(0))
        .unwrap();
    assert_eq!(playlists, 0, "the set is from before the import");
    assert_eq!(world.playlists().len(), 1);
}

#[test]
fn a_refused_backup_creates_nothing() {
    let world = World::new("import-refused");
    world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let list = world.dir.join("lists").join("one.m3u8");
    fs::write(&list, "../mount/Music/a.flac\n").unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };
    // `backups` is a file, so no set can be created in it.
    let mut layout = world.fixture.layout();
    let blocker = layout.backups.with_file_name("not-a-folder");
    fs::write(&blocker, b"x").unwrap();
    layout.backups = blocker;

    let error = world.import_with(&files, &layout).unwrap_err();
    assert!(error.contains("nothing was changed"), "{error}");
    assert!(world.playlists().is_empty(), "no playlist");
    assert!(world.events().is_empty(), "no event");
}

#[test]
fn nothing_resolving_creates_no_playlist_and_takes_no_backup() {
    let world = World::new("import-none");
    let list = world.dir.join("lists").join("none.m3u8");
    fs::write(&list, "#PLAYLIST:Nope\nhttp://a/b.mp3\nnot/here.flac\n").unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };
    let report = world.import(&files).unwrap().unwrap();
    assert_eq!(report.playlist, None);
    assert_eq!((report.added, report.total), (0, 2));
    assert_eq!(report.misses.len(), 2);
    assert!(world.sets().is_empty());
    assert!(world.playlists().is_empty());
    assert!(world.events().is_empty());
}

#[test]
fn a_cancelled_dialog_and_a_file_with_no_entries() {
    let world = World::new("import-cancel");
    assert_eq!(world.import(&Chosen::default()).unwrap(), None);
    let list = world.dir.join("lists").join("empty.m3u8");
    fs::write(&list, "#EXTM3U\n# only a note\n\n").unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };
    let error = world.import(&files).unwrap_err();
    assert!(error.contains("lists no tracks"), "{error}");
    let gone = Chosen {
        open: Some(world.dir.join("lists").join("gone.m3u8")),
        ..Chosen::default()
    };
    let error = world.import(&gone).unwrap_err();
    assert!(error.contains("could not be read"), "{error}");
    assert!(
        !error.contains("gone.m3u8"),
        "no path in the message: {error}"
    );
}

#[test]
fn a_file_over_ten_megabytes_or_twenty_thousand_entries_is_refused_before_anything() {
    let world = World::new("import-bounds");
    let big = world.dir.join("lists").join("big.m3u8");
    let file = fs::File::create(&big).unwrap();
    file.set_len(m3u8::MAX_BYTES + 1).unwrap();
    drop(file);
    let files = Chosen {
        open: Some(big),
        ..Chosen::default()
    };
    let error = world.import(&files).unwrap_err();
    assert!(error.contains("10 MB"), "{error}");

    let many = world.dir.join("lists").join("many.m3u8");
    fs::write(&many, "x.flac\n".repeat(m3u8::MAX_ENTRIES + 1)).unwrap();
    let files = Chosen {
        open: Some(many),
        ..Chosen::default()
    };
    let error = world.import(&files).unwrap_err();
    assert!(error.contains("20000"), "{error}");
    assert!(world.sets().is_empty());
    assert!(world.playlists().is_empty());
}

#[test]
fn a_long_label_and_name_do_not_stop_an_import() {
    let world = World::new("import-name");
    world.put("a.flac", "tone-a.flac", "Tone A", "Artist A");
    let list = world.dir.join("lists").join("long.m3u8");
    fs::write(
        &list,
        format!("#PLAYLIST:{}\n../mount/Music/a.flac\n", "n".repeat(500)),
    )
    .unwrap();
    let files = Chosen {
        open: Some(list),
        ..Chosen::default()
    };
    let report = world.import(&files).unwrap().unwrap();
    assert_eq!(
        report.playlist.unwrap().name.chars().count(),
        playlists::NAME_MAX_CHARS
    );
}

#[test]
fn the_import_and_export_code_never_logs() {
    // The misses name the user's files. They go to the UI and nowhere else.
    for source in [
        include_str!("../playlist_transfer.rs"),
        include_str!("../../library/m3u8.rs"),
    ] {
        let code = source.split("#[cfg(test)]").next().unwrap();
        for forbidden in [
            "tracing::",
            "println!",
            "eprintln!",
            "dbg!",
            " log::",
            "(log::",
        ] {
            assert!(!code.contains(forbidden), "found {forbidden}");
        }
    }
}
