//! Tests of the tag editor's logic over temp folders: real fixture files (the
//! committed tones of `oxitide-local`'s tests), a real `local.db`, a real
//! `library.db`. Nothing touches the app's data folders.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use oxitide_core::{AlbumRef, TrackRef};
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::index::Index;
use oxitide_local::scan::{scan, NoopObserver, ScanOptions};
use oxitide_local::tag_write::WritePolicy;
use oxitide_local::tags;
use oxitide_local::volume::{LibraryRoot, VolumeKind};
use serde_json::json;

use super::*;
use crate::library::favorites::Item;
use crate::library::testing::{day, Scratch};
use crate::library::{open, Library};
use crate::sources::local::testing::{drive, folder, FakeLookup, USB};
use crate::sources::scan_host::WriteGate;

const TONE_A: &[u8] = include_bytes!("../../../../oxitide-local/tests/fixtures/tone-a.flac");
const TONE_B: &[u8] = include_bytes!("../../../../oxitide-local/tests/fixtures/tone-b.flac");
const TONE_A_NO_MD5: &[u8] =
    include_bytes!("../../../../oxitide-local/tests/fixtures/tone-a-no-md5.flac");
const TRUNCATED: &[u8] = include_bytes!("../../../../oxitide-local/tests/fixtures/truncated.wav");

/// A secret no message may carry.
const SECRET: &str = "Zq-Secret-Title-Zq";

/// A record of what a job told the app.
#[derive(Default)]
struct Recorder {
    progress: Mutex<Vec<ProgressDto>>,
    moved: Mutex<Vec<(String, String, String)>>,
    rescans: AtomicUsize,
    finished: AtomicUsize,
}

impl JobEvents for Recorder {
    fn progress(&self, progress: &ProgressDto) {
        self.progress.lock().unwrap().push(progress.clone());
    }

    fn favorite_moved(&self, kind: &str, from: &str, to: &str) {
        self.moved
            .lock()
            .unwrap()
            .push((kind.to_owned(), from.to_owned(), to.to_owned()));
    }

    fn rescan(&self, _root: &LibraryRoot) {
        self.rescans.fetch_add(1, Ordering::SeqCst);
    }

    fn finished(&self) {
        self.finished.fetch_add(1, Ordering::SeqCst);
    }
}

/// A music folder, scanned into a `local.db`, with a `library.db` beside it.
struct Rig {
    _scratch: Scratch,
    music: PathBuf,
    job_env: JobEnv,
    store: Arc<Library>,
    gate: Arc<WriteGate>,
    state: Arc<TagEditing>,
    events: Recorder,
    runtime: tokio::runtime::Runtime,
}

impl Rig {
    /// `files`: `(name, bytes)` written into the music folder, then scanned.
    fn new(tag: &str, files: &[(&str, &[u8])]) -> Self {
        let scratch = Scratch::new(tag);
        let music = scratch.root().join("Music");
        fs::create_dir_all(&music).unwrap();
        for (name, bytes) in files {
            fs::write(music.join(name), bytes).unwrap();
        }
        let mount = scratch.root().to_string_lossy().into_owned();
        let lookup = FakeLookup::with(vec![drive(USB, &mount, VolumeKind::Internal)]);
        let root = folder(USB, "Music");
        let index = Arc::new(Index::open(scratch.root().join("local.db")).unwrap().index);
        let report = scan(
            &index,
            std::slice::from_ref(&root),
            lookup.as_ref(),
            &ScanOptions::default(),
            &mut NoopObserver,
        );
        assert_eq!(report.failed, 0, "the fixtures scan");
        let catalog = LocalCatalog::new(Arc::clone(&index), lookup, vec![root]).unwrap();
        let store = Arc::new(open(&scratch.layout(), day(0)).unwrap());
        let job_env = JobEnv {
            env: Env {
                index,
                catalog: Arc::new(LocalLibrary { catalog }),
            },
            library: Some(Arc::clone(&store)),
            prefer_folder_art: false,
            // One try, no wait: a file that is in use fails at once.
            policy: WritePolicy {
                in_use_attempts: 1,
                in_use_delay: std::time::Duration::ZERO,
                ..WritePolicy::default()
            },
        };
        Self {
            _scratch: scratch,
            music,
            job_env,
            store,
            gate: Arc::new(WriteGate::default()),
            state: Arc::new(TagEditing::default()),
            events: Recorder::default(),
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        }
    }

    fn env(&self) -> &Env {
        &self.job_env.env
    }

    /// The track of the file named `name`, as the index knows it.
    fn track(&self, name: &str) -> TrackRef {
        match oxitide_local::audio_key::audio_key(&self.music.join(name)) {
            Ok(key) => key.track_ref(),
            // A file whose audio cannot be read to the end has a `meta:` key made
            // from its tags: the catalog knows it.
            Err(_) => self.only_meta_track(),
        }
    }

    fn only_meta_track(&self) -> TrackRef {
        use oxitide_core::{Library as _, Page, SortDirection, TrackQuery, TrackSort};
        let query = TrackQuery {
            sort: TrackSort::Title,
            direction: SortDirection::Ascending,
            filter: None,
            artist: None,
            album: None,
            genres: Vec::new(),
            page: Page {
                offset: 0,
                limit: 100,
            },
        };
        let tracks = self
            .runtime
            .block_on(self.job_env.env.catalog.catalog.tracks(&query))
            .unwrap();
        let mut meta = tracks
            .items
            .into_iter()
            .map(|summary| summary.track)
            .filter(|track| track.id().starts_with('m'));
        let found = meta.next().expect("a track with a meta key");
        assert!(meta.next().is_none(), "one meta track in the fixture");
        found
    }

    fn album_of(&self, track: &TrackRef) -> AlbumRef {
        album_of(self.env(), track).expect("the track has an album")
    }

    fn edits(&self, change: serde_json::Value, names: &[&str]) -> Vec<EditDto> {
        names
            .iter()
            .map(|name| {
                serde_json::from_value(json!({
                    "ref": self.track(name).as_str(),
                    "change": change,
                }))
                .unwrap()
            })
            .collect()
    }

    fn job(&self, edits: Vec<EditDto>) -> LocalTagsReportDto {
        let prepared = self.state.prepare("job-1".to_owned(), edits).unwrap();
        let claim = self.gate.claim().expect("the gate is free");
        run_job(&self.job_env, &self.state, &self.events, claim, prepared)
    }

    fn read_file(&self, name: &str) -> tags::EditableTags {
        tags::read_editable(&self.music.join(name)).unwrap()
    }
}

#[test]
fn a_flac_is_read_in_full_with_its_cover_left_out_when_it_has_none() {
    let rig = Rig::new("read", &[("a.flac", TONE_A)]);
    let read = read_tags(rig.env(), &[rig.track("a.flac")]);
    let entry = &read[0];
    assert_eq!(entry.error, None);
    assert!(entry.editable, "{entry:?}");
    assert_eq!(entry.format, Some("flac"));
    assert_eq!(entry.file_name.as_deref(), Some("a.flac"));
    let values = entry.tags.as_ref().expect("the tags are read");
    assert_eq!(values.artists, vec!["OxiTide".to_owned()]);
    assert_eq!(values.album.as_deref(), Some("V2 audio key fixtures"));
    assert!(entry.cover.is_none());
}

#[test]
fn a_meta_key_file_is_listed_but_not_editable_and_an_unresolved_ref_is_an_entry() {
    let rig = Rig::new("read-meta", &[("cut.wav", TRUNCATED), ("a.flac", TONE_A)]);
    let meta = rig.track("cut.wav");
    assert!(
        meta.id().starts_with('m'),
        "a damaged wav has a meta key: {meta}"
    );
    let unknown = TrackRef::parse("local:fabcdefghijklmnopqrstuvwxy2").unwrap();
    let foreign = TrackRef::parse("tidal:5").unwrap();
    let read = read_tags(rig.env(), &[meta, unknown, foreign]);
    assert!(!read[0].editable);
    assert_eq!(read[0].reason, Some("meta_key"), "{:?}", read[0]);
    assert_eq!(read[0].file_name.as_deref(), Some("cut.wav"));
    assert_eq!(read[1].error, Some("not_found"));
    assert_eq!(read[2].error, Some("not_found"));
    assert!(!read[1].editable && read[1].tags.is_none());

    fs::remove_file(rig.music.join("a.flac")).unwrap();
    let gone = read_tags(rig.env(), &[rig.track_of_deleted(TONE_A)]);
    assert_eq!(gone[0].error, Some("file_gone"));
}

impl Rig {
    /// The track of fixture bytes, whether or not the file is still there.
    fn track_of_deleted(&self, bytes: &[u8]) -> TrackRef {
        let copy = self.music.join("probe.flac");
        fs::write(&copy, bytes).unwrap();
        let track = self.track("probe.flac");
        fs::remove_file(copy).unwrap();
        track
    }
}

#[test]
fn a_job_saves_every_file_in_order_and_tells_the_index() {
    let rig = Rig::new(
        "job",
        &[
            ("a.flac", TONE_A),
            ("b.flac", TONE_B),
            ("c.flac", TONE_A_NO_MD5),
        ],
    );
    let names = ["a.flac", "b.flac", "c.flac"];
    let before = rig.album_of(&rig.track("a.flac"));
    let report = rig.job(rig.edits(
        json!({ "album": { "set": "New Album" }, "year": { "set": "2019-05-01" } }),
        &names,
    ));
    assert_eq!(report.failed, Vec::new());
    assert_eq!(report.saved.len(), 3);
    assert_eq!(report.saved[0], rig.track("a.flac"));

    for name in names {
        let file = rig.read_file(name);
        assert_eq!(file.tags.album.as_deref(), Some("New Album"));
        assert_eq!(file.date.as_deref(), Some("2019-05-01"));
    }
    // The index follows without a scan: the album's ref moved, and the report says so.
    let after = rig.album_of(&rig.track("a.flac"));
    assert_ne!(before, after);
    assert_eq!(
        report.album_moves,
        vec![AlbumMoveDto {
            from: before,
            to: after
        }]
    );

    let progress = rig.events.progress.lock().unwrap().clone();
    let done: Vec<u32> = progress.iter().map(|progress| progress.done).collect();
    assert_eq!(done, vec![0, 1, 2, 3], "a start and one event per file");
    assert!(progress
        .iter()
        .all(|p| p.total == 3 && p.job == "job-1" && !p.waiting));
    assert_eq!(rig.events.finished.load(Ordering::SeqCst), 1);
    assert_eq!(rig.events.rescans.load(Ordering::SeqCst), 0);
}

// The file is a temp copy that is made writable again so the folder can be removed.
#[allow(clippy::permissions_set_readonly_false)]
#[test]
fn a_failed_file_is_reported_with_a_code_and_the_others_are_saved() {
    let rig = Rig::new("job-fail", &[("a.flac", TONE_A), ("b.flac", TONE_B)]);
    let locked = rig.music.join("a.flac");
    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&locked, permissions).unwrap();

    let report = rig.job(rig.edits(
        json!({ "title": { "set": SECRET }, "genres": { "set": ["Jazz"] } }),
        &["a.flac", "b.flac"],
    ));
    assert_eq!(report.saved, vec![rig.track("b.flac")]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].track, rig.track("a.flac"));
    assert_eq!(report.failed[0].failure.code, "read_only");
    assert!(!report.failed[0].restorable);
    let json = serde_json::to_string(&report).unwrap();
    assert!(
        !json.contains(SECRET),
        "no message carries a tag value: {json}"
    );
    assert_eq!(rig.read_file("b.flac").tags.title.as_deref(), Some(SECRET));
    assert_ne!(rig.read_file("a.flac").tags.title.as_deref(), Some(SECRET));

    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(&locked, permissions).unwrap();
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_without_delete_sharing_is_in_use_and_the_others_are_saved() {
    use std::os::windows::fs::OpenOptionsExt;
    let rig = Rig::new("job-in-use", &[("a.flac", TONE_A), ("b.flac", TONE_B)]);
    // Share read and write, not delete: a replace cannot take the file.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(rig.music.join("a.flac"))
        .unwrap();
    let report = rig.job(rig.edits(json!({ "album": { "set": "Held" } }), &["a.flac", "b.flac"]));
    assert_eq!(report.saved, vec![rig.track("b.flac")]);
    assert_eq!(report.failed[0].failure.code, "in_use");
    drop(held);
    assert_ne!(rig.read_file("a.flac").tags.album.as_deref(), Some("Held"));

    // Retry re-runs only the failed ref.
    let retried = rig.job(rig.edits(json!({ "album": { "set": "Held" } }), &["a.flac"]));
    assert_eq!(retried.saved, vec![rig.track("a.flac")]);
}

#[test]
fn a_meta_key_file_fails_with_not_reliable() {
    let rig = Rig::new("job-meta", &[("cut.wav", TRUNCATED)]);
    let report = rig.job(rig.edits(json!({ "album": { "set": "X" } }), &["cut.wav"]));
    assert_eq!(report.failed[0].failure.code, "not_reliable");
}

#[test]
fn an_invalid_value_is_a_field_level_failure_and_the_file_is_untouched() {
    let rig = Rig::new("job-invalid", &[("a.flac", TONE_A)]);
    let before = fs::read(rig.music.join("a.flac")).unwrap();
    let report = rig.job(rig.edits(json!({ "year": { "set": "19" } }), &["a.flac"]));
    let failure = &report.failed[0].failure;
    assert_eq!(
        (failure.code, failure.field, failure.reason),
        ("invalid", Some("year"), Some("date_format"))
    );
    assert_eq!(fs::read(rig.music.join("a.flac")).unwrap(), before);
}

#[test]
fn a_folder_image_becomes_the_cover_and_a_picked_one_comes_by_token() {
    let rig = Rig::new("job-cover", &[("a.flac", TONE_A), ("b.flac", TONE_B)]);
    // A real 2x2 PNG, made here.
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    fs::write(rig.music.join("cover.png"), &png).unwrap();

    let report = rig.job(rig.edits(
        json!({ "frontCover": { "set": { "source": "folder" } } }),
        &["a.flac"],
    ));
    assert_eq!(report.failed, Vec::new(), "{report:?}");
    let cover = rig
        .read_file("a.flac")
        .cover
        .expect("the cover is embedded");
    assert_eq!(cover.data, png);

    // A picked image, by token.
    let image = rig.music.join("picked.png");
    fs::write(&image, &png).unwrap();
    let (picked, preview) = load_cover(&image).unwrap();
    assert!(preview.unwrap().starts_with("data:image/jpeg;base64,"));
    let token = rig.state.keep_cover(picked);
    let report = rig.job(rig.edits(
        json!({ "frontCover": { "set": { "source": "file", "token": token } } }),
        &["b.flac"],
    ));
    assert_eq!(report.failed, Vec::new());
    assert!(rig.read_file("b.flac").cover.is_some());

    // And removed.
    let report = rig.job(rig.edits(json!({ "frontCover": { "clear": true } }), &["a.flac"]));
    assert_eq!(report.failed, Vec::new());
    assert!(rig.read_file("a.flac").cover.is_none());
}

#[test]
fn a_folder_without_an_image_fails_that_file_only() {
    let rig = Rig::new("job-no-folder-image", &[("a.flac", TONE_A)]);
    let report = rig.job(rig.edits(
        json!({ "frontCover": { "set": { "source": "folder" } } }),
        &["a.flac"],
    ));
    let failure = &report.failed[0].failure;
    assert_eq!(
        (failure.code, failure.reason),
        ("invalid", Some("no_folder_image"))
    );
}

#[test]
fn a_favorite_album_moves_to_the_new_ref_after_a_rename() {
    let rig = Rig::new(
        "job-favorites",
        &[
            ("a.flac", TONE_A),
            ("b.flac", TONE_B),
            ("c.flac", TONE_A_NO_MD5),
        ],
    );
    let old = rig.album_of(&rig.track("a.flac"));
    let local = Arc::clone(&rig.job_env.env.catalog);
    rig.runtime
        .block_on(favorites::set(
            Arc::clone(&rig.store),
            Ok(local),
            Item::Album(old.clone()),
            true,
        ))
        .unwrap();

    let report = rig.job(rig.edits(
        json!({ "album": { "set": "Renamed" } }),
        &["a.flac", "b.flac", "c.flac"],
    ));
    let new = rig.album_of(&rig.track("a.flac"));
    assert_ne!(old, new);
    assert_eq!(
        report.favorites_moved,
        vec![FavoriteMoveDto {
            kind: "album",
            from: old.as_str().to_owned(),
            to: new.as_str().to_owned()
        }]
    );
    assert_eq!(
        rig.events.moved.lock().unwrap().clone(),
        vec![(
            "album".to_owned(),
            old.as_str().to_owned(),
            new.as_str().to_owned()
        )]
    );
    let stored = rig
        .runtime
        .block_on(favorites::read_set(Arc::clone(&rig.store), None))
        .unwrap();
    assert_eq!(
        stored.albums,
        vec![new],
        "the stored row moved, not a later re-find"
    );
}

#[test]
fn a_favorite_album_stays_while_other_tracks_still_belong_to_it() {
    let rig = Rig::new(
        "job-favorites-partial",
        &[("a.flac", TONE_A), ("b.flac", TONE_B)],
    );
    let old = rig.album_of(&rig.track("a.flac"));
    let local = Arc::clone(&rig.job_env.env.catalog);
    rig.runtime
        .block_on(favorites::set(
            Arc::clone(&rig.store),
            Ok(local),
            Item::Album(old.clone()),
            true,
        ))
        .unwrap();
    let report = rig.job(rig.edits(json!({ "album": { "set": "Elsewhere" } }), &["a.flac"]));
    assert_eq!(report.favorites_moved, Vec::new());
    let stored = rig
        .runtime
        .block_on(favorites::read_set(Arc::clone(&rig.store), None))
        .unwrap();
    assert_eq!(stored.albums, vec![old]);
}

// ---------------------------------------------------------------------------
// The DTO

fn dto(value: serde_json::Value) -> Result<TagChangeDto, serde_json::Error> {
    serde_json::from_value(value)
}

fn no_cover() -> impl FnMut(&CoverSourceDto) -> Result<CoverImage, Failure> {
    |_| panic!("no cover is asked for")
}

#[test]
fn each_field_is_absent_set_or_cleared() {
    let change = dto(json!({
        "title": { "set": "T" },
        "artists": { "set": ["A", "B"] },
        "album": { "clear": true },
        "trackNumber": { "set": 3 },
        "trackTotal": { "clear": true },
        "compilation": { "set": true },
    }))
    .unwrap()
    .to_change(&mut no_cover())
    .unwrap();
    assert_eq!(change.title, Some(Edit::Set("T".to_owned())));
    assert_eq!(
        change.artists,
        Some(Edit::Set(vec!["A".to_owned(), "B".to_owned()]))
    );
    assert_eq!(change.album, Some(Edit::Clear));
    assert_eq!(change.track_number, Some(Edit::Set(3)));
    assert_eq!(change.track_total, Some(Edit::Clear));
    assert_eq!(change.compilation, Some(Edit::Set(true)));
    assert_eq!(change.album_artist, None);
    assert_eq!(change.year, None);
    assert_eq!(change.front_cover, None);
}

#[test]
fn a_field_is_set_or_cleared_never_both_never_neither_and_unknown_fields_are_refused() {
    for bad in [
        json!({ "title": { "set": "T", "clear": true } }),
        json!({ "title": {} }),
        json!({ "title": { "clear": false } }),
    ] {
        let failure = dto(bad).unwrap().to_change(&mut no_cover()).unwrap_err();
        assert_eq!((failure.code, failure.field), ("invalid", Some("title")));
    }
    assert!(dto(json!({ "titel": { "set": "T" } })).is_err());
    assert!(dto(json!({ "title": { "set": "T", "extra": 1 } })).is_err());
}

#[test]
fn cover_sources_are_a_token_the_folder_or_a_clear() {
    let mut asked = Vec::new();
    let mut resolve = |source: &CoverSourceDto| {
        asked.push(source.clone());
        Ok(CoverImage {
            mime: CoverMime::Png,
            data: vec![1],
        })
    };
    let file = dto(json!({ "frontCover": { "set": { "source": "file", "token": "t1" } } }))
        .unwrap()
        .to_change(&mut resolve)
        .unwrap();
    assert!(matches!(file.front_cover, Some(Edit::Set(_))));
    let folder = dto(json!({ "frontCover": { "set": { "source": "folder" } } }))
        .unwrap()
        .to_change(&mut resolve)
        .unwrap();
    assert!(matches!(folder.front_cover, Some(Edit::Set(_))));
    let clear = dto(json!({ "frontCover": { "clear": true } }))
        .unwrap()
        .to_change(&mut resolve)
        .unwrap();
    assert_eq!(clear.front_cover, Some(Edit::Clear));
    assert_eq!(
        asked,
        vec![
            CoverSourceDto::File {
                token: "t1".to_owned()
            },
            CoverSourceDto::Folder
        ]
    );
    // A path is not a source.
    assert!(
        dto(json!({ "frontCover": { "set": { "source": "path", "path": "C:/x.png" } } })).is_err()
    );
}

#[test]
fn a_stale_cover_token_refuses_the_job_before_anything_is_written() {
    let state = TagEditing::default();
    let track = "local:f".to_owned() + &"a".repeat(26);
    let edit: EditDto = serde_json::from_value(json!({
        "ref": track,
        "change": { "frontCover": { "set": { "source": "file", "token": "gone" } } },
    }))
    .unwrap();
    let failure = state.prepare("j".to_owned(), vec![edit]).unwrap_err();
    assert_eq!(failure.code, "cover_expired");

    // Only the newest covers are kept.
    let first = state.keep_cover(PickedCover {
        mime: CoverMime::Png,
        data: vec![1],
    });
    let second = state.keep_cover(PickedCover {
        mime: CoverMime::Png,
        data: vec![2],
    });
    let third = state.keep_cover(PickedCover {
        mime: CoverMime::Png,
        data: vec![3],
    });
    assert!(state.cover(&first).is_none());
    assert!(state.cover(&second).is_some() && state.cover(&third).is_some());
}

#[test]
fn a_job_request_is_checked_before_it_runs() {
    let state = TagEditing::default();
    let local = "local:f".to_owned() + &"a".repeat(26);
    let edit = |reference: &str| -> EditDto {
        serde_json::from_value(json!({ "ref": reference, "change": { "title": { "set": "T" } } }))
            .unwrap()
    };
    assert_eq!(
        state
            .prepare(String::new(), vec![edit(&local)])
            .unwrap_err()
            .code,
        "invalid_job"
    );
    assert_eq!(
        state.prepare("j".to_owned(), Vec::new()).unwrap_err().code,
        "no_edits"
    );
    assert_eq!(
        state
            .prepare("j".to_owned(), vec![edit(&local), edit(&local)])
            .unwrap_err()
            .code,
        "duplicate"
    );
    assert_eq!(
        state
            .prepare("j".to_owned(), vec![edit("tidal:5")])
            .unwrap_err()
            .code,
        "not_local"
    );
    assert!(state.prepare("j".to_owned(), vec![edit(&local)]).is_ok());
}

// ---------------------------------------------------------------------------
// Picking a cover

#[test]
fn a_picked_image_is_checked_by_its_bytes_size_and_decoding() {
    let dir = Scratch::new("pick");
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.root().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(4, 4)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let (cover, preview) = load_cover(&write("ok.png", &png)).unwrap();
    assert_eq!(
        (cover.mime, cover.data.as_slice()),
        (CoverMime::Png, png.as_slice())
    );
    assert!(preview.is_some());
    // The name does not decide: a text file named .png is refused, a missing one too.
    assert_eq!(
        load_cover(&write("text.png", b"hello")).unwrap_err().code,
        "cover_not_image"
    );
    assert_eq!(
        load_cover(&dir.root().join("none.png")).unwrap_err().code,
        "cover_unreadable"
    );
    // A PNG header with nothing behind it does not decode.
    let broken = write("broken.png", &[0x89, b'P', b'N', b'G', 1, 2, 3]);
    assert_eq!(load_cover(&broken).unwrap_err().code, "cover_unreadable");
    // Too large: sparse file is enough, the size is checked before the read.
    let big = dir.root().join("big.png");
    let file = fs::File::create(&big).unwrap();
    file.set_len(COVER_MAX_BYTES + 1).unwrap();
    assert_eq!(load_cover(&big).unwrap_err().code, "cover_too_large");
}

struct FixedImage(Option<PathBuf>);

impl ImagePicker for FixedImage {
    fn pick_image(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<PathBuf>> + Send + '_>> {
        Box::pin(std::future::ready(self.0.clone()))
    }
}

#[tokio::test]
async fn the_cover_picker_keeps_the_image_behind_a_token_and_a_cancel_keeps_nothing() {
    let dir = Scratch::new("pick-keep");
    let path = dir.root().join("c.png");
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(4, 4)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    fs::write(&path, &png).unwrap();
    let state = Arc::new(TagEditing::default());
    let picked = pick_cover(&FixedImage(Some(path)), Arc::clone(&state))
        .await
        .unwrap()
        .expect("an image was picked");
    assert_eq!(picked.mime, "image/png");
    assert_eq!(picked.size, png.len() as u64);
    assert!(state.cover(&picked.token).is_some());
    assert!(pick_cover(&FixedImage(None), state)
        .await
        .unwrap()
        .is_none());
}

// ---------------------------------------------------------------------------
// Restore

impl Rig {
    /// Simulates a replace that lost the original: the file is moved to its copy name
    /// and the job's memory of it is set, as `write_one` sets it.
    fn lose_original(&self, name: &str) -> (TrackRef, PathBuf, PathBuf) {
        let track = self.track(name);
        let original = self.music.join(name);
        let copy = tag_write::copy_path(&original).unwrap();
        let resolved = resolve(self.env(), &track).unwrap();
        fs::rename(&original, &copy).unwrap();
        self.state.keep_copy(
            &track,
            KeptCopy {
                original: original.clone(),
                copy: copy.clone(),
                location: resolved.location,
            },
        );
        (track, original, copy)
    }
}

#[test]
fn restore_puts_the_kept_copy_back_and_records_it() {
    let rig = Rig::new("restore", &[("a.flac", TONE_A)]);
    let (track, original, copy) = rig.lose_original("a.flac");
    assert!(rig.state.restorable(&track));
    let claim = rig.gate.claim().unwrap();
    let restored = restore(&rig.job_env, &rig.state, &rig.events, claim, &track).unwrap();
    assert_eq!(restored.track, track);
    assert!(original.is_file() && !copy.exists());
    assert!(!rig.state.restorable(&track));
    assert_eq!(rig.events.finished.load(Ordering::SeqCst), 1);
    // The row is the file's again.
    let found = rig.env().index.track(&track).unwrap().unwrap();
    assert_eq!(
        found.locations[0].size,
        fs::metadata(&original).unwrap().len()
    );
}

#[test]
fn restore_never_overwrites_a_file_that_took_the_original_name() {
    let rig = Rig::new("restore-taken", &[("a.flac", TONE_A)]);
    let (track, original, copy) = rig.lose_original("a.flac");
    fs::write(&original, b"somebody else's file").unwrap();
    let claim = rig.gate.claim().unwrap();
    let failure = restore(&rig.job_env, &rig.state, &rig.events, claim, &track).unwrap_err();
    assert_eq!(failure.code, "original_exists");
    assert_eq!(fs::read(&original).unwrap(), b"somebody else's file");
    assert!(copy.is_file(), "the kept copy is untouched");
    assert!(rig.state.restorable(&track), "it can be tried again");
}

#[test]
fn restore_without_a_kept_copy_or_with_the_copy_gone_is_refused() {
    let rig = Rig::new("restore-none", &[("a.flac", TONE_A)]);
    let claim = rig.gate.claim().unwrap();
    let failure = restore(
        &rig.job_env,
        &rig.state,
        &rig.events,
        claim,
        &rig.track("a.flac"),
    )
    .unwrap_err();
    assert_eq!(failure.code, "not_restorable");

    let (track, _original, copy) = rig.lose_original("a.flac");
    fs::remove_file(copy).unwrap();
    let claim = rig.gate.claim().unwrap();
    let failure = restore(&rig.job_env, &rig.state, &rig.events, claim, &track).unwrap_err();
    assert_eq!(failure.code, "not_restorable");
    assert!(!rig.state.restorable(&track));
}

// ---------------------------------------------------------------------------
// The gate and the messages

#[test]
fn a_second_claim_is_refused_while_a_job_holds_the_gate() {
    let gate = Arc::new(WriteGate::default());
    let first = gate.claim().expect("the first claim");
    assert!(gate.claim().is_none(), "a second job is busy");
    drop(first);
    assert!(gate.claim().is_some());
}

#[test]
fn every_write_error_has_a_stable_code_and_no_message_repeats_a_value() {
    use oxitide_local::tag_write::{TagField, TagProblem, VerifyCheck};
    let cases: Vec<(WriteError, &str)> = vec![
        (WriteError::NotReliable, "not_reliable"),
        (WriteError::UnsupportedFormat, "unsupported"),
        (
            WriteError::UnsupportedTag(TagProblem::Id3v22),
            "unsupported",
        ),
        (WriteError::ReadOnly, "read_only"),
        (WriteError::FolderNotWritable, "read_only"),
        (
            WriteError::NoSpace {
                needed: 2,
                available: 1,
            },
            "no_space",
        ),
        (WriteError::InUse, "in_use"),
        (WriteError::Busy, "busy"),
        (WriteError::Stale, "stale"),
        (
            WriteError::VerifyFailed(VerifyCheck::Frames),
            "verify_failed",
        ),
        (WriteError::Format(SECRET.to_owned()), "other"),
        (WriteError::Unreadable(SECRET.to_owned()), "unreadable"),
        (
            WriteError::OriginalMissing {
                copy: PathBuf::from("x"),
            },
            "original_missing",
        ),
        (
            WriteError::Io {
                step: oxitide_local::tag_write::WriteStep::Inspect,
                source: std::io::Error::from(std::io::ErrorKind::NotFound),
            },
            "gone",
        ),
        (
            WriteError::InvalidChange {
                field: TagField::AlbumArtist,
                reason: InvalidReason::Separator,
            },
            "invalid",
        ),
    ];
    for (error, code) in cases {
        let failure = failure_of(&error);
        assert_eq!(failure.code, code, "{error}");
        assert!(!failure.message.contains(SECRET), "{error}");
    }
    let invalid = failure_of(&WriteError::InvalidChange {
        field: TagField::AlbumArtist,
        reason: InvalidReason::Separator,
    });
    assert_eq!(
        (invalid.field, invalid.reason),
        (Some("album_artist"), Some("separator"))
    );
}
