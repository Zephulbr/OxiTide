//! Preview adoption (T60), on temporary folders laid out like the real ones:
//! `<temp>/OxiTide` (a 1.x root, from the T59 fixtures) beside
//! `<temp>/OxiTide Preview` (a preview root with an `import.json`, V2 files, a
//! `library.db` and a `local.db` with rows, and library backup sets). No real
//! id, token or data folder is ever read or written.

mod set_aside;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use super::super::tests::{
    at, backup_dir, backups, db_rows, fill_v1, history, io_error, json_of, lyrics, marker_of,
    normalized, now, palettes, session_v1, set_mtime, shown, snapshot, write, write_at,
    write_bytes, Temp, ART, CONFIG_TOML, DATE, NOW_SECS, V1_MTIME_SECS,
};
use super::super::{
    notice_for, run_if_needed, run_with, startup, startup_with, Failure, NoticeOutcome,
    BACKUP_PREFIX, LOCK_FILE, MANIFEST_FILE, TMP_SUFFIX,
};
use super::*;
use crate::config::Config;
use crate::history::HistoryRecord;

/// The preview's `imported_at`: 2026-11-12T00:00:00Z.
const IMPORTED: &str = "2026-11-12T00:00:00Z";
const IMPORTED_SECS: i64 = 1_794_441_600;
/// The preview's session was saved on 2026-11-18, after 1.x's (2026-09-21).
const PREVIEW_MTIME_SECS: u64 = 1_795_000_000;
/// A 1.x session saved on 2026-11-24, after the preview's.
const V1_NEWER_SECS: u64 = 1_795_500_000;
/// A port the user picked in the preview.
const PREVIEW_PORT: u16 = 47_900;
const DEVICE: &str = "{0.0.0.00000000}.{dac}";

/// A 1.x root beside a preview root, in one temporary folder.
struct Roots {
    temp: Temp,
    root: PathBuf,
    preview: PathBuf,
}

impl Roots {
    fn new(tag: &str) -> Self {
        let roots = Self::empty(tag);
        fill_v1(&roots.root);
        fill_v1_since_import(&roots.root);
        fill_preview(&roots.preview);
        roots
    }

    /// Nothing in either root yet.
    fn empty(tag: &str) -> Self {
        let temp = Temp::new(tag);
        let root = temp.path().join("OxiTide");
        let preview = temp.path().join("OxiTide Preview");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&preview).unwrap();
        Self {
            temp,
            root,
            preview,
        }
    }

    fn config(&self) -> PathBuf {
        config_dir(&self.root)
    }

    fn preview_config(&self) -> PathBuf {
        config_dir(&self.preview)
    }

    /// A preview file as the notice names it.
    fn preview_shown(&self, path: &Path) -> String {
        relative(self.temp.path(), path)
    }

    fn run(&self) -> Result<Option<MigrationReport>, MigrationError> {
        run_if_needed(&self.root, Some(&self.preview), now())
    }

    fn run_with(&self, hook: Hook<'_>) -> Result<Option<MigrationReport>, MigrationError> {
        run_with(&self.root, Some(&self.preview), now(), hook)
    }
}

fn track(id: &str) -> TrackRef {
    serde_json::from_value(serde_json::json!(id)).unwrap()
}

fn record(base: &HistoryRecord, id: &str, started_at: i64, listened_ms: u64) -> HistoryRecord {
    HistoryRecord {
        track_id: track(id),
        started_at,
        listened_ms,
        ..base.clone()
    }
}

fn history_records() -> Vec<HistoryRecord> {
    crate::history::parse_file(&history()).unwrap()
}

fn caps(rate: u32, bits: u16) -> serde_json::Value {
    serde_json::json!({
        "exclusive": true, "max_rate": rate, "max_bits": bits, "hw_volume": null,
        "shared_rate": null, "shared_bits": null, "source": "played"
    })
}

/// What 1.x wrote after the import, beside what the T59 fixtures hold.
fn fill_v1_since_import(root: &Path) {
    let config = config_dir(root);
    let records = history_records();
    let base = &records[1];
    // Before the import (the preview's copy lacks it: it is not carried), after
    // it, and one the preview also recorded (same track, same start).
    let extra = [
        record(base, "tidal:31", IMPORTED_SECS - 10, 1_000),
        record(base, "tidal:30", IMPORTED_SECS + 50, 2_000),
        record(base, "tidal:20", IMPORTED_SECS + 100, 3_000),
    ];
    let text = format!(
        "{}{}",
        history(),
        crate::history::encode_file(&extra).unwrap()
    );
    write_at(&config.join("history.jsonl"), &text, V1_MTIME_SECS);
    let devices =
        serde_json::json!({ "played": { "dev-a": caps(192_000, 24), "dev-b": caps(44_100, 16) } });
    write_at(
        &config.join("device_caps.json"),
        &devices.to_string(),
        V1_MTIME_SECS,
    );
    write_at(
        &config.join("cache/album_dates.json"),
        r#"{"version":1,"albums":{"11":{"date":"2001-01-01","fetched_at":1}}}"#,
        V1_MTIME_SECS,
    );
}

/// 1.x's settings as the preview import left them (the preview identity's
/// values; `the_import_resets_exactly_what_adoption_restores` checks this
/// against `import.rs`).
fn as_imported(v1: &Config) -> Config {
    let mut config = v1.clone();
    config.cache.dir.clear();
    config.remote.enabled = false;
    config.remote.port = crate::identity::PREVIEW.remote_port;
    config.hotkeys = crate::config::HotkeysConfig::default();
    config.scrobbling.lastfm_enabled = false;
    config.scrobbling.listenbrainz_enabled = false;
    config.integrations.discord = false;
    config.audio.output_device.clear();
    for prefs in config.audio.devices.values_mut() {
        prefs.mode = OutputMode::Shared;
    }
    config
}

fn v1_config() -> Config {
    Config::parse(CONFIG_TOML).unwrap()
}

/// The preview's settings: as imported, then a port and a history limit the
/// user changed there.
fn preview_config() -> Config {
    let mut config = as_imported(&v1_config());
    config.remote.port = PREVIEW_PORT;
    config.history.max_entries = 77;
    config
}

fn preview_session() -> crate::session::Session {
    let mut session = crate::session::parse(&session_v1()).unwrap();
    session.position_ms = 777;
    session
}

/// `library.db`, a backup set of it, and a `local.db`, made once by the real
/// modules and written as bytes into every preview root, so every root built
/// from them is the same.
struct Databases {
    library: Vec<u8>,
    set_name: String,
    set_files: Vec<(String, Vec<u8>)>,
    local: Vec<u8>,
}

fn databases() -> &'static Databases {
    static DATABASES: OnceLock<Databases> = OnceLock::new();
    DATABASES.get_or_init(|| {
        let temp = Temp::new("databases");
        let layout = crate::library::Layout {
            database: temp.path().join("library.db"),
            backups: temp.path().join("backups"),
            protected: Vec::new(),
        };
        let library = crate::library::open(&layout, now()).unwrap();
        crate::library::testing::add_favorite(&library, "local:aaaa");
        crate::library::testing::add_favorite(&library, "tidal:42");
        let set =
            crate::library::backup::take_set(&layout, crate::library::backup::Reason::Daily, now())
                .unwrap();
        drop(library);
        let mut set_files: Vec<(String, Vec<u8>)> = fs::read_dir(&set.path)
            .unwrap()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).unwrap(),
                )
            })
            .collect();
        set_files.sort();

        let local = temp.path().join("local.db");
        drop(oxitide_local::index::Index::open(&local).unwrap());
        {
            let connection = rusqlite::Connection::open(&local).unwrap();
            connection
                .execute(
                    "INSERT INTO artists (id, name) VALUES ('local:artist-1', 'Artist One')",
                    [],
                )
                .unwrap();
        }
        for base in [&layout.database, &local] {
            for suffix in ["-wal", "-shm", "-journal"] {
                assert!(!sidecar(base, suffix).exists(), "{suffix} left open");
            }
        }
        Databases {
            library: fs::read(&layout.database).unwrap(),
            set_name: set.name,
            set_files,
            local: fs::read(&local).unwrap(),
        }
    })
}

/// A preview root as a preview build leaves it.
fn fill_preview(preview: &Path) {
    let config = config_dir(preview);
    write(
        &preview.join(crate::import::MARKER_FILE),
        &serde_json::json!({
            "version": 1, "imported_at": IMPORTED, "from": "the 1.x root",
            "files": [], "skipped": []
        })
        .to_string(),
    );
    write_at(
        &config.join("config.toml"),
        &preview_config().to_toml().unwrap(),
        PREVIEW_MTIME_SECS,
    );
    write_at(
        &config.join("session.json"),
        &crate::session::encode(&preview_session()).unwrap(),
        PREVIEW_MTIME_SECS,
    );
    // The imported records, one play of its own, and a line it is appending.
    let records = history_records();
    let mut kept = records.clone();
    kept.push(record(&records[1], "tidal:20", IMPORTED_SECS + 100, 5_000));
    let text = format!(
        "{}{}",
        crate::history::encode_file(&kept).unwrap(),
        r#"{"version":1,"track_id":"tidal:21""#
    );
    write_at(&config.join("history.jsonl"), &text, PREVIEW_MTIME_SECS);
    let devices =
        serde_json::json!({ "played": { "dev-a": caps(96_000, 24), "dev-c": caps(48_000, 16) } });
    write(&config.join("device_caps.json"), &devices.to_string());
    write(
        &config.join("cache/track_flags.json"),
        r#"{"version":1,"tracks":{"tidal:5":{"explicit":false,"fetched_at":20},"tidal:6":{"ai":true,"fetched_at":21}}}"#,
    );
    write(
        &config.join("cache/lyrics.json"),
        &lyrics().replace("\"7\"", "\"tidal:8\""),
    );
    write(
        &config.join("cache/palettes.json"),
        // 2.0's own version: the light palettes of version 6 are dropped (artwork.rs).
        &palettes()
            .replace("\"version\":6", "\"version\":7")
            .replace(&format!("dark|{ART}"), &format!("light|tidal:{ART}")),
    );
    write(
        &config.join("cache/album_dates.json"),
        r#"{"version":1,"albums":{"12":{"date":"2002-02-02","fetched_at":2}}}"#,
    );
    let databases = databases();
    write_bytes(&config.join("library.db"), &databases.library);
    write_bytes(&preview.join("local.db"), &databases.local);
    for (name, bytes) in &databases.set_files {
        write_bytes(
            &preview.join("backups").join(&databases.set_name).join(name),
            bytes,
        );
    }
    // A set whose manifest does not read, and one still being built.
    write(
        &preview.join("backups/20261101T000000Z-daily/manifest.json"),
        "not json",
    );
    write(
        &preview.join("backups/20261101T000000Z-daily/library.db"),
        "x",
    );
    write(
        &preview.join("backups/20261102T000000Z-daily.partial/library.db"),
        "x",
    );
    write(
        &config.join("cast_devices.json"),
        r#"{"version":1,"devices":[{"id":"cast-1","name":"Living room","last_used":5}]}"#,
    );
    // One whole line, and one it is appending.
    write(
        &config.join("tidal_formats.jsonl"),
        "{\"id\":\"42\",\"tier\":\"LOSSLESS\",\"bit_depth\":16,\"sample_rate\":44100}\n{\"id\":\"4",
    );
    write(&config.join("updates.json"), r#"{"notes_seen":"2.0.0-3"}"#);
    // The preview's own copies of what stays 1.x's, and what is never carried.
    write(&config.join("cast.json"), r#"{"version":1}"#);
    write(
        &config.join("remote.json"),
        r#"{"version":1,"devices":[{"name":"preview phone"}]}"#,
    );
    write(&config.join("tidal_session.json"), r#"{"userId":2}"#);
    write(&preview.join("logs/oxitide-preview.2026-11-20.log"), "log");
    write(
        &config.join("cache/77646172-lossless-0000000000000002.fmp4"),
        "audio",
    );
}

/// A clean adoption's result, to compare re-runs against.
fn reference() -> BTreeMap<String, serde_json::Value> {
    let roots = Roots::new("adopt-reference");
    roots.run().unwrap().unwrap();
    normalized(&roots.root)
}

/// A root's snapshot without what a run adds (its backups and its lock).
fn without_run_files(mut files: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    files.retain(|path, _| !path.starts_with(BACKUP_PREFIX) && path != LOCK_FILE);
    files
}

/// The favorites' refs, read through an `immutable` connection (nothing is
/// written beside the file).
fn favorites(path: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open_with_flags(
        immutable_uri(path).unwrap(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap();
    let mut statement = connection
        .prepare("SELECT ref FROM favorites ORDER BY ref")
        .unwrap();
    let refs = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    refs
}

fn session_position(path: &Path) -> u64 {
    crate::session::parse(&fs::read_to_string(path).unwrap())
        .unwrap()
        .position_ms
}

#[test]
fn the_fixed_times_are_the_ones_the_tests_expect() {
    assert_eq!(parse_rfc3339_utc(IMPORTED), Some(IMPORTED_SECS));
    const { assert!(V1_MTIME_SECS < PREVIEW_MTIME_SECS && PREVIEW_MTIME_SECS < V1_NEWER_SECS) };
}

#[test]
fn a_preview_root_is_adopted_end_to_end() {
    let roots = Roots::new("adopt-full");
    let (root, config, preview_config) = (&roots.root, roots.config(), roots.preview_config());
    let preview_before = snapshot(&roots.preview);
    let root_before = snapshot(root);

    let report = roots.run().unwrap().unwrap();

    // The marker.
    let marker = &report.marker;
    assert_eq!(marker_of(root), *marker);
    assert_eq!(marker.outcome, Outcome::Adopted);
    assert_eq!(marker.at, format!("{DATE}T22:13:20Z"));
    assert_eq!(marker.since.as_deref(), Some(IMPORTED));
    assert_eq!(
        marker.backup_dir.as_deref(),
        Some(backup_dir(root, "").display().to_string().as_str())
    );
    assert_eq!(
        marker.preview_root.as_deref(),
        Some(roots.preview.display().to_string().as_str())
    );
    let set = format!("backups/{}", databases().set_name);
    let mut expected_files: Vec<String> = [
        "config.toml",
        "session.json",
        "session.parked.json",
        "history.jsonl",
        "cache/track_flags.json",
        "cache/lyrics.json",
        "cache/palettes.json",
        "cache/album_dates.json",
        "device_caps.json",
        "library.db",
        "cast_devices.json",
        "tidal_formats.jsonl",
    ]
    .iter()
    .map(|name| shown(root, name))
    .collect();
    expected_files.push("local.db".to_string());
    expected_files.push(set.clone());
    assert_eq!(marker.files, expected_files);
    assert_eq!(
        marker.kept,
        ["remote.json", "tidal_session.json", "tidal-scheme.reg"]
            .iter()
            .map(|name| shown(root, name))
            .collect::<Vec<_>>()
    );
    assert!(marker.skipped.is_empty(), "{:?}", marker.skipped);
    let notice = notice_for(None, Some(root)).unwrap();
    assert_eq!(notice.outcome, NoticeOutcome::Adopted);
    assert_eq!(notice.since.as_deref(), Some(IMPORTED));
    assert_eq!(
        notice.backup_dir,
        Some(backup_dir(root, "").display().to_string())
    );

    // Settings (M7-D3): the preview's, with 1.x's values for the fields the
    // import reset and the preview kept; the port the user changed stays.
    let settings = Config::parse(&fs::read_to_string(config.join("config.toml")).unwrap()).unwrap();
    let mut expected = v1_config();
    expected.remote.port = PREVIEW_PORT;
    expected.history.max_entries = 77;
    assert_eq!(settings, expected);

    // The queue (M7-D4): the preview wrote it last; the parked one only 1.x had.
    assert_eq!(session_position(&config.join("session.json")), 777);
    let parked = json_of(&config.join("session.parked.json"));
    assert_eq!(parked["version"], 2);
    assert_eq!(parked["queue"][0]["track_id"], "tidal:101");

    // History (M7-D2): the preview's complete lines, then 1.x's plays since
    // the import that the preview lacks, in time order.
    let records =
        crate::history::parse_file(&fs::read_to_string(config.join("history.jsonl")).unwrap())
            .unwrap();
    let plays: Vec<(String, i64, u64)> = records
        .iter()
        .map(|r| (r.track_id.to_string(), r.started_at, r.listened_ms))
        .collect();
    assert_eq!(
        plays,
        vec![
            ("tidal:12".to_string(), 1, 1_000),
            ("tidal:13".to_string(), 2, 40_000),
            ("tidal:30".to_string(), IMPORTED_SECS + 50, 2_000),
            ("tidal:20".to_string(), IMPORTED_SECS + 100, 5_000),
        ]
    );

    // Unions.
    let flags = json_of(&config.join("cache/track_flags.json"));
    assert_eq!(
        flags["tracks"]["tidal:5"],
        serde_json::json!({"explicit": false, "ai": false, "fetched_at": 20})
    );
    assert_eq!(flags["tracks"]["tidal:6"]["ai"], true);
    let devices = json_of(&config.join("device_caps.json"));
    assert_eq!(devices["played"]["dev-a"], caps(192_000, 24));
    assert_eq!(devices["played"]["dev-b"], caps(44_100, 16));
    assert_eq!(devices["played"]["dev-c"], caps(48_000, 16));
    let lyrics = json_of(&config.join("cache/lyrics.json"));
    assert!(lyrics["tracks"].get("tidal:7").is_some());
    assert!(lyrics["tracks"].get("tidal:8").is_some());
    let palettes = json_of(&config.join("cache/palettes.json"));
    assert!(palettes["palettes"]
        .get(format!("dark|tidal:{ART}"))
        .is_some());
    assert!(palettes["palettes"]
        .get(format!("light|tidal:{ART}"))
        .is_some());
    let dates = json_of(&config.join("cache/album_dates.json"));
    assert_eq!(dates["albums"]["11"]["date"], "2001-01-01");
    assert_eq!(dates["albums"]["12"]["date"], "2002-02-02");

    // From the preview (M7-D5): the databases, copied through SQLite, with
    // their rows; the complete backup set; the Connect devices.
    let library = config.join("library.db");
    assert_eq!(favorites(&library), ["local:aaaa", "tidal:42"]);
    assert_eq!(
        db_rows(&library),
        db_rows(&preview_config.join("library.db"))
    );
    assert_eq!(
        db_rows(&root.join("local.db"))["artists"],
        serde_json::json!(["local:artist-1|Artist One"])
    );
    for database in [library.clone(), root.join("local.db")] {
        let connection = rusqlite::Connection::open_with_flags(
            immutable_uri(&database).unwrap(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .unwrap();
        let check: String = connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
        let mode: String = connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "delete", "{}", database.display());
    }
    crate::library::check_set_folder(&under(root, &set)).unwrap();
    assert!(!root.join("backups/20261101T000000Z-daily").exists());
    assert!(!root.join("backups/20261102T000000Z-daily.partial").exists());
    assert_eq!(
        fs::read(config.join("cast_devices.json")).unwrap(),
        fs::read(preview_config.join("cast_devices.json")).unwrap()
    );

    assert_eq!(
        fs::read_to_string(config.join("tidal_formats.jsonl")).unwrap(),
        "{\"id\":\"42\",\"tier\":\"LOSSLESS\",\"bit_depth\":16,\"sample_rate\":44100}\n",
        "whole lines only"
    );

    // Kept from 1.x, byte for byte; never carried from the preview.
    for name in [
        "remote.json",
        "tidal_session.json",
        "tidal-scheme.reg",
        "config.toml.tmp",
    ] {
        let path = shown(root, name);
        assert_eq!(
            snapshot(root).get(&path),
            root_before.get(&path),
            "{name} changed"
        );
    }
    for name in [
        "cast.json",
        "updates.json",
        "cache/77646172-lossless-0000000000000002.fmp4",
        crate::import::MARKER_FILE,
    ] {
        assert!(!under(&config, name).exists(), "{name} was carried");
    }
    assert!(!root.join(crate::import::MARKER_FILE).exists());
    assert!(!root.join("logs/oxitide-preview.2026-11-20.log").exists());
    for (name, _) in super::super::tests::AUDIO {
        assert!(under(&config, name).exists(), "the audio cache was touched");
    }

    // Nothing of the run is left but the marker, the lock and the backup.
    for path in snapshot(root).keys() {
        assert!(!path.starts_with(JOURNAL_DIR), "left the journal: {path}");
        assert!(!path.ends_with(TMP_SUFFIX), "left a temp file: {path}");
        assert!(
            !path.contains(".replaced-"),
            "moved something aside: {path}"
        );
    }
    assert_eq!(backups(root), vec![format!("{BACKUP_PREFIX}{DATE}")]);

    // The preview root (M7-D6): byte for byte as it was, nothing beside it.
    assert_eq!(snapshot(&roots.preview), preview_before);

    // Done: a second start does nothing.
    let done = snapshot(root);
    assert_eq!(roots.run().unwrap(), None);
    assert_eq!(snapshot(root), done);
}

#[test]
fn each_reset_setting_comes_from_1x_only_while_the_preview_kept_it() {
    let v1 = v1_config();
    // Unchanged in the preview: every one of them comes back.
    assert_eq!(adopt_settings(as_imported(&v1), &v1, false), v1);

    // Changed in the preview: the preview's value stays.
    let mut other_v1 = v1.clone();
    other_v1.scrobbling.lastfm_enabled = false;
    other_v1.scrobbling.listenbrainz_enabled = false;
    other_v1.integrations.discord = false;
    other_v1.remote.enabled = false;
    let mut changed = as_imported(&v1);
    changed.cache.dir = "E:\\preview-cache".into();
    changed.remote.enabled = true;
    changed.remote.port = PREVIEW_PORT;
    changed.hotkeys.next = "Ctrl+Alt+KeyN".into();
    changed.scrobbling.lastfm_enabled = true;
    changed.scrobbling.listenbrainz_enabled = true;
    changed.integrations.discord = true;
    changed.audio.output_device = "{preview-device}".into();
    let adopted = adopt_settings(changed.clone(), &other_v1, false);
    assert_eq!(adopted.cache.dir, "E:\\preview-cache");
    assert!(adopted.remote.enabled);
    assert_eq!(adopted.remote.port, PREVIEW_PORT);
    // The table is one setting: no 1.x chord joins the preview's.
    assert_eq!(adopted.hotkeys, changed.hotkeys);
    assert!(adopted.scrobbling.lastfm_enabled);
    assert!(adopted.scrobbling.listenbrainz_enabled);
    assert!(adopted.integrations.discord);
    assert_eq!(adopted.audio.output_device, "{preview-device}");

    // The port is compared with the preview identity's default, not this
    // build's: only that value means "the import set it".
    let mut v1_port = v1.clone();
    v1_port.remote.port = 47_830;
    let mut preview = as_imported(&v1);
    assert_eq!(
        adopt_settings(preview.clone(), &v1_port, false).remote.port,
        47_830
    );
    preview.remote.port = crate::identity::RELEASE.remote_port;
    assert_eq!(
        adopt_settings(preview, &v1_port, false).remote.port,
        crate::identity::RELEASE.remote_port,
        "a port the user set in the preview stays, even the release default"
    );

    // Per device: a device still shared in the preview takes 1.x's mode; one
    // the user changed there keeps its own; one only 1.x lists is not added.
    let prefs = |mode: OutputMode| crate::config::DevicePrefs {
        mode,
        ..Default::default()
    };
    let mut v1_devices = v1.clone();
    v1_devices.audio.devices = [
        (DEVICE.to_string(), prefs(OutputMode::Exclusive)),
        ("{other}".to_string(), prefs(OutputMode::Shared)),
        ("{only-1x}".to_string(), prefs(OutputMode::Exclusive)),
    ]
    .into_iter()
    .collect();
    let mut preview = as_imported(&v1);
    preview.audio.devices = [
        (DEVICE.to_string(), prefs(OutputMode::Shared)),
        ("{other}".to_string(), prefs(OutputMode::Exclusive)),
    ]
    .into_iter()
    .collect();
    let devices = adopt_settings(preview, &v1_devices, false).audio.devices;
    let modes: Vec<(&str, OutputMode)> = devices
        .iter()
        .map(|(id, prefs)| (id.as_str(), prefs.mode))
        .collect();
    assert_eq!(
        modes,
        [
            (DEVICE, OutputMode::Exclusive),
            ("{other}", OutputMode::Exclusive)
        ]
    );
}

/// 1.x's old global `exclusive = true` belonged to its selected device; the
/// import cleared it before `Config::parse` could move it there.
#[test]
fn the_old_exclusive_switch_comes_back_on_1x_s_device() {
    let text = format!("[audio]\noutput_device = \"{DEVICE}\"\nexclusive = true\n");
    assert!(legacy_exclusive(&text));
    assert!(!legacy_exclusive(CONFIG_TOML));
    assert!(!legacy_exclusive("not = [valid"));
    let v1 = Config::parse(&text).unwrap();
    assert_eq!(v1.audio.devices[DEVICE].mode, OutputMode::Exclusive);
    let mut preview = as_imported(&v1);
    preview.audio.devices.clear();
    let adopted = adopt_settings(preview.clone(), &v1, true);
    assert_eq!(adopted.audio.output_device, DEVICE);
    assert_eq!(adopted.audio.devices[DEVICE].mode, OutputMode::Exclusive);
    // Without the old switch, a device the preview does not list stays out.
    assert!(adopt_settings(preview, &v1, false).audio.devices.is_empty());
}

/// The rule undoes exactly what the preview build's import does: checked
/// against `import.rs` itself, which runs in the preview identity only.
#[cfg(not(feature = "release-identity"))]
#[test]
fn the_import_resets_exactly_what_adoption_restores() {
    let v1 = v1_config();
    let reset = crate::import::reset_imported_settings(CONFIG_TOML.as_bytes()).unwrap();
    let imported = Config::parse(std::str::from_utf8(&reset).unwrap()).unwrap();
    assert_eq!(imported, as_imported(&v1));
    assert_eq!(adopt_settings(imported, &v1, false), v1);

    let legacy = format!("[audio]\noutput_device = \"{DEVICE}\"\nexclusive = true\n");
    let v1 = Config::parse(&legacy).unwrap();
    let reset = crate::import::reset_imported_settings(legacy.as_bytes()).unwrap();
    let imported = Config::parse(std::str::from_utf8(&reset).unwrap()).unwrap();
    assert_eq!(adopt_settings(imported, &v1, true), v1);
}

/// M7-D4: the side that wrote the queue last, by the original's time recorded
/// in the backup's manifest, so a re-run after a crash decides the same way.
#[test]
fn the_queue_comes_from_the_side_that_wrote_it_last() {
    // 1.x wrote it after the preview did.
    let roots = Roots::new("adopt-queue-1x");
    set_mtime(&roots.config().join("session.json"), V1_NEWER_SECS);
    roots.run().unwrap().unwrap();
    assert_eq!(
        session_position(&roots.config().join("session.json")),
        4_200
    );

    // A crash after the backup: the backup's copy is newer than both (it was
    // made now), but the manifest keeps the original's time.
    for (v1_secs, expected) in [(V1_MTIME_SECS, 777), (V1_NEWER_SECS, 4_200)] {
        let roots = Roots::new("adopt-queue-rerun");
        set_mtime(&roots.config().join("session.json"), v1_secs);
        let crash = |step: &Step| {
            if *step == Step::BackupComplete {
                std::panic::resume_unwind(Box::new("injected crash"));
            }
            Ok(())
        };
        let crashed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| roots.run_with(&crash)));
        assert!(crashed.is_err());
        roots.run().unwrap().unwrap();
        assert_eq!(backups(&roots.root).len(), 1, "the backup was reused");
        assert_eq!(
            session_position(&roots.config().join("session.json")),
            expected,
            "1.x at {v1_secs}"
        );
    }

    // A manifest from before the field counts 1.x as older.
    let roots = Roots::new("adopt-queue-old-manifest");
    set_mtime(&roots.config().join("session.json"), V1_NEWER_SECS);
    let stop = |step: &Step| match step {
        Step::BackupComplete => Err(io_error("stopped")),
        _ => Ok(()),
    };
    roots.run_with(&stop).unwrap_err();
    let manifest_path = backup_dir(&roots.root, "").join(MANIFEST_FILE);
    let mut manifest = json_of(&manifest_path);
    for entry in manifest["files"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("mtime");
    }
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    roots.run().unwrap().unwrap();
    assert_eq!(backups(&roots.root).len(), 1, "the backup was reused");
    assert_eq!(session_position(&roots.config().join("session.json")), 777);
}

#[test]
fn history_merges_by_track_and_start_in_time_order() {
    let base = &history_records()[0];
    let preview = vec![
        record(base, "tidal:1", 100, 1),
        record(base, "tidal:2", 200, 2),
        record(base, "tidal:3", 300, 3),
    ];
    let v1 = vec![
        record(base, "tidal:9", 50, 9),   // before the import: out
        record(base, "tidal:2", 200, 20), // the preview's own play: out
        record(base, "tidal:4", 250, 4),
        record(base, "tidal:5", 150, 5),
        record(base, "tidal:4", 250, 40), // the same play twice in 1.x: once
        record(base, "tidal:6", 300, 6),  // same second, another track: in
    ];
    let merged = merge_history(preview, v1, 150);
    let plays: Vec<(String, i64, u64)> = merged
        .iter()
        .map(|r| (r.track_id.to_string(), r.started_at, r.listened_ms))
        .collect();
    assert_eq!(
        plays,
        vec![
            ("tidal:1".to_string(), 100, 1),
            ("tidal:5".to_string(), 150, 5),
            ("tidal:2".to_string(), 200, 2),
            ("tidal:4".to_string(), 250, 4),
            ("tidal:3".to_string(), 300, 3),
            ("tidal:6".to_string(), 300, 6),
        ]
    );
}

/// A side that does not read is never half-merged: the other side's file is
/// used whole, and the one that did not read is listed.
#[test]
fn a_side_that_does_not_read_is_listed_and_the_other_used_whole() {
    // The preview's history does not read: 1.x's, all of it, migrated.
    let roots = Roots::new("adopt-history-preview-bad");
    let preview_history = roots.preview_config().join("history.jsonl");
    write(&preview_history, "not a record\n");
    let report = roots.run().unwrap().unwrap();
    let records = crate::history::parse_file(
        &fs::read_to_string(roots.config().join("history.jsonl")).unwrap(),
    )
    .unwrap();
    assert_eq!(records.len(), 5, "every 1.x play");
    assert_eq!(
        report.marker.skipped,
        vec![SkippedFile {
            file: roots.preview_shown(&preview_history),
            reason: "line 1 did not read".into()
        }]
    );

    // 1.x's does not read: the preview's; the 1.x file stays in the backup.
    let roots = Roots::new("adopt-history-1x-bad");
    write(&roots.config().join("history.jsonl"), "not a record\n");
    let report = roots.run().unwrap().unwrap();
    let records = crate::history::parse_file(
        &fs::read_to_string(roots.config().join("history.jsonl")).unwrap(),
    )
    .unwrap();
    assert_eq!(records.len(), 3, "the preview's complete lines");
    assert_eq!(
        report.marker.skipped,
        vec![SkippedFile {
            file: relative(
                &roots.root,
                &backup_dir(&roots.root, "").join("history.jsonl")
            ),
            reason: "line 1 did not read".into()
        }]
    );
    assert_eq!(
        fs::read_to_string(backup_dir(&roots.root, "").join("history.jsonl")).unwrap(),
        "not a record\n"
    );
}

#[test]
fn a_preview_config_that_does_not_parse_falls_back_to_1x_s() {
    let roots = Roots::new("adopt-config-bad");
    let path = roots.preview_config().join("config.toml");
    write(&path, "not = [valid");
    let report = roots.run().unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Adopted);
    assert_eq!(
        Config::parse(&fs::read_to_string(roots.config().join("config.toml")).unwrap()).unwrap(),
        v1_config()
    );
    assert_eq!(
        report.marker.skipped,
        vec![SkippedFile {
            file: roots.preview_shown(&path),
            reason: "did not read".into()
        }]
    );
    let notice = notice_for(None, Some(&roots.root)).unwrap();
    assert_eq!(notice.skipped, vec![roots.preview_shown(&path)]);
}

#[test]
fn a_preview_root_without_import_json_is_not_adopted() {
    let roots = Roots::new("adopt-no-marker");
    fs::remove_file(roots.preview.join(crate::import::MARKER_FILE)).unwrap();
    let preview_before = snapshot(&roots.preview);
    let report = roots.run().unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Migrated);
    assert_eq!(report.marker.since, None);
    assert!(!roots.config().join("library.db").exists());
    assert_eq!(
        session_position(&roots.config().join("session.json")),
        4_200
    );
    assert_eq!(snapshot(&roots.preview), preview_before);
}

/// An `import.json` that does not read: stopping is safer than writing
/// `migrated`, which would leave the preview's data behind for good.
#[test]
fn an_import_json_that_does_not_read_stops_the_run_and_changes_nothing() {
    for marker in [
        "not json",
        r#"{"version":1,"imported_at":"yesterday","from":"x","files":[]}"#,
    ] {
        let roots = Roots::new("adopt-bad-marker");
        write(&roots.preview.join(crate::import::MARKER_FILE), marker);
        let (root_before, preview_before) = (snapshot(&roots.root), snapshot(&roots.preview));
        let error = roots.run().unwrap_err();
        assert_eq!(error.backup_dir, None);
        assert_eq!(snapshot(&roots.root), root_before, "{marker}");
        assert_eq!(snapshot(&roots.preview), preview_before);
        assert_eq!(
            startup(
                false,
                || Some((roots.root.clone(), Some(roots.preview.clone()))),
                now()
            ),
            Some(Failure { backup_dir: None })
        );
    }
}

#[test]
fn a_preview_alone_is_adopted_without_a_backup() {
    let roots = Roots::empty("adopt-preview-only");
    fill_preview(&roots.preview);
    // Never changed in the preview: the port comes back as the release one.
    let mut settings = preview_config();
    settings.remote.port = crate::identity::PREVIEW.remote_port;
    write(
        &roots.preview_config().join("config.toml"),
        &settings.to_toml().unwrap(),
    );
    let report = roots.run().unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Adopted);
    assert_eq!(report.marker.backup_dir, None);
    assert!(report.marker.kept.is_empty());
    assert!(backups(&roots.root).is_empty());
    let adopted =
        Config::parse(&fs::read_to_string(roots.config().join("config.toml")).unwrap()).unwrap();
    assert_eq!(adopted.remote.port, crate::identity::RELEASE.remote_port);
    assert_eq!(adopted.history.max_entries, 77);
    assert_eq!(session_position(&roots.config().join("session.json")), 777);
    assert_eq!(
        favorites(&roots.config().join("library.db")),
        ["local:aaaa", "tidal:42"]
    );
    let notice = notice_for(None, Some(&roots.root)).unwrap();
    assert_eq!(notice.outcome, NoticeOutcome::Adopted);
    assert_eq!(notice.backup_dir, None);
}

/// The SQLite copies read the preview's databases while the preview has them
/// open, including rows still only in its `-wal`, and write nothing there.
#[test]
fn the_databases_are_copied_while_the_preview_has_them_open() {
    let roots = Roots::new("adopt-live");
    let library = roots.preview_config().join("library.db");
    let writer = rusqlite::Connection::open(&library).unwrap();
    writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    writer
        .execute(
            "INSERT INTO favorites (kind, ref, added_at) VALUES ('track', 'tidal:99', 0)",
            [],
        )
        .unwrap();
    assert!(sidecar(&library, "-wal").exists() && sidecar(&library, "-shm").exists());
    let main = fs::read(&library).unwrap();
    let wal = fs::read(sidecar(&library, "-wal")).unwrap();

    let report = roots.run().unwrap().unwrap();

    assert!(report.marker.skipped.is_empty());
    assert_eq!(
        favorites(&roots.config().join("library.db")),
        ["local:aaaa", "tidal:42", "tidal:99"]
    );
    // The preview's database and its log are as they were; only SQLite's own
    // shared-memory index (`-shm`) is used to read them, as the preview's
    // readers do.
    assert_eq!(fs::read(&library).unwrap(), main);
    assert_eq!(fs::read(sidecar(&library, "-wal")).unwrap(), wal);
    assert!(!sidecar(&library, "-journal").exists());
    drop(writer);
}

/// Whatever the root holds where an adopted file goes, that the backup does not
/// hold byte for byte (a database, or a file the app wrote after a failed run),
/// is moved aside and kept.
#[test]
fn whatever_else_is_where_an_adopted_file_goes_is_kept_aside() {
    let roots = Roots::new("adopt-aside");
    let stop = |step: &Step| match step {
        Step::BackupComplete => Err(io_error("stopped")),
        _ => Ok(()),
    };
    roots.run_with(&stop).unwrap_err();
    // The app started on the root and wrote these.
    let config = roots.config();
    write(&config.join("cast_devices.json"), "app wrote this");
    write(&config.join("library.db"), "app's library");
    write(&config.join("library.db-wal"), "app's log");

    let report = roots.run().unwrap().unwrap();
    assert_eq!(backups(&roots.root).len(), 1, "the backup was reused");
    assert!(report
        .marker
        .files
        .contains(&shown(&roots.root, "library.db")));
    let stamp = stamp(now());
    let aside = |name: &str| config.join(format!("{name}.replaced-{stamp}"));
    assert_eq!(
        fs::read_to_string(aside("cast_devices.json")).unwrap(),
        "app wrote this"
    );
    assert_eq!(
        fs::read_to_string(aside("library.db")).unwrap(),
        "app's library"
    );
    assert_eq!(
        fs::read_to_string(sidecar(&aside("library.db"), "-wal")).unwrap(),
        "app's log"
    );
    assert!(!sidecar(&config.join("library.db"), "-wal").exists());
    assert_eq!(
        favorites(&config.join("library.db")),
        ["local:aaaa", "tidal:42"]
    );
}

#[test]
fn a_damaged_preview_database_is_left_out_and_listed() {
    let roots = Roots::new("adopt-damaged");
    let library = roots.preview_config().join("library.db");
    write_bytes(&library, &[7_u8; 4096]);
    write(
        &roots
            .preview_config()
            .join(crate::library::DEGRADED_MARKER_FILE),
        r#"{"since":"2026-11-20T00:00:00Z"}"#,
    );
    let preview_before = snapshot(&roots.preview);
    let report = roots.run().unwrap().unwrap();
    assert_eq!(
        report.marker.skipped,
        vec![SkippedFile {
            file: roots.preview_shown(&library),
            reason: DAMAGED.into()
        }]
    );
    assert!(!roots.config().join("library.db").exists());
    // The marker only means anything beside its library.
    assert!(!roots
        .config()
        .join(crate::library::DEGRADED_MARKER_FILE)
        .exists());
    // The rest came over, the backup sets too (the library restores from them).
    assert!(roots.root.join("local.db").exists());
    assert!(roots
        .root
        .join("backups")
        .join(&databases().set_name)
        .exists());
    assert_eq!(snapshot(&roots.preview), preview_before);
}

/// A crash (the process stopping, nothing cleaned up) after any step: before
/// the commit the root is the 1.x data as it was, and the next start ends
/// exactly where an uninterrupted run does; after it, the next start finishes
/// the same plan.
#[test]
fn a_crash_after_any_step_re_runs_to_the_same_root() {
    let expected = reference();
    let steps = {
        let roots = Roots::new("adopt-steps");
        let seen = Mutex::new(Vec::new());
        let hook = |step: &Step| {
            seen.lock().unwrap().push(step.clone());
            Ok(())
        };
        roots.run_with(&hook).unwrap().unwrap();
        seen.into_inner().unwrap()
    };
    let committed = steps
        .iter()
        .position(|step| *step == Step::Committed)
        .expect("a commit");
    for wanted in [Step::BackupComplete, Step::PlanWritten, Step::BeforeMarker] {
        assert!(steps.contains(&wanted), "{wanted:?} in {steps:?}");
    }
    assert!(steps.iter().any(|step| matches!(step, Step::Staged(_))));
    assert!(steps.iter().any(|step| matches!(step, Step::Applied(_))));

    for (index, step) in steps.iter().enumerate() {
        let roots = Roots::new("adopt-crash");
        let root_before = snapshot(&roots.root);
        let preview_before = snapshot(&roots.preview);
        let passed = AtomicUsize::new(0);
        let hook = |_: &Step| {
            if passed.fetch_add(1, Ordering::SeqCst) == index {
                std::panic::resume_unwind(Box::new("injected crash"));
            }
            Ok(())
        };
        let crashed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| roots.run_with(&hook)));
        assert!(crashed.is_err(), "no crash at {step:?}");
        assert!(!roots.root.join(MARKER_FILE).exists(), "{step:?}");
        if index < committed {
            // What the app would start on: the 1.x files as they were.
            let mut after = without_run_files(snapshot(&roots.root));
            after.retain(|path, _| !path.starts_with(JOURNAL_DIR));
            assert_eq!(after, without_run_files(root_before.clone()), "{step:?}");
        }

        roots.run().unwrap().unwrap();
        assert_eq!(
            normalized(&roots.root),
            expected,
            "after a crash at {step:?}"
        );
        assert_eq!(snapshot(&roots.preview), preview_before, "{step:?}");
    }
}

/// After the commit the plan is finished without the preview: neither a
/// damaged `import.json` nor a removed preview root stops it.
#[test]
fn a_committed_adoption_finishes_without_the_preview() {
    let expected = reference();
    for removed in [false, true] {
        let roots = Roots::new("adopt-commit-then-gone");
        let crash = |step: &Step| {
            if *step == Step::Committed {
                std::panic::resume_unwind(Box::new("injected crash"));
            }
            Ok(())
        };
        let crashed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| roots.run_with(&crash)));
        assert!(crashed.is_err());
        if removed {
            fs::remove_dir_all(&roots.preview).unwrap();
        } else {
            write(&roots.preview.join(crate::import::MARKER_FILE), "not json");
        }
        roots.run().unwrap().unwrap();
        assert_eq!(normalized(&roots.root), expected, "removed: {removed}");
    }
}

/// A failure while applying undoes every step: the root is the 1.x data as it
/// was, the journal is gone, and the next start adopts.
#[test]
fn a_failure_while_applying_is_undone() {
    let roots = Roots::new("adopt-fails");
    let before = snapshot(&roots.root);
    let history = shown(&roots.root, "history.jsonl");
    let hook = |step: &Step| match step {
        Step::Applied(file) if *file == history => Err(io_error("disk full")),
        _ => Ok(()),
    };
    let error = roots.run_with(&hook).unwrap_err();
    assert!(error.message.contains("undone"), "{error}");
    assert_eq!(error.backup_dir, Some(backup_dir(&roots.root, "")));
    assert_eq!(without_run_files(snapshot(&roots.root)), before);

    roots.run().unwrap().unwrap();
    assert_eq!(backups(&roots.root).len(), 1, "the backup was reused");
    assert_eq!(normalized(&roots.root), reference());
}

/// A panic while applying is caught at startup, and the app goes on in this
/// process: the adoption is undone first, and the notice names the backup.
#[test]
fn a_panic_while_applying_is_undone_before_the_app_goes_on() {
    let roots = Roots::new("adopt-panics");
    let before = snapshot(&roots.root);
    let library = shown(&roots.root, "library.db");
    let hook = |step: &Step| {
        if matches!(step, Step::Applied(file) if *file == library) {
            std::panic::resume_unwind(Box::new("injected panic"));
        }
        Ok(())
    };
    let failure = startup_with(
        false,
        || Some((roots.root.clone(), Some(roots.preview.clone()))),
        |root, preview| run_with(root, preview, now(), &hook),
    );
    assert_eq!(
        failure,
        Some(Failure {
            backup_dir: Some(backup_dir(&roots.root, "").display().to_string())
        })
    );
    assert_eq!(without_run_files(snapshot(&roots.root)), before);

    roots.run().unwrap().unwrap();
    assert_eq!(normalized(&roots.root), reference());
}

/// A journal left beside a finished run is removed only while it holds nothing
/// but the plan and empty folders.
#[test]
fn a_finished_run_s_journal_is_cleaned_up_only_when_empty() {
    let roots = Roots::new("adopt-leftover");
    roots.run().unwrap().unwrap();
    let journal = roots.root.join(JOURNAL_DIR);
    fs::create_dir_all(journal.join(STAGED_DIR).join("config")).unwrap();
    write(&journal.join(PLAN_FILE), "{}");
    assert_eq!(roots.run().unwrap(), None);
    assert!(!journal.exists());

    write(&journal.join(STAGED_DIR).join("config/x.json"), "kept");
    assert_eq!(roots.run().unwrap(), None);
    assert_eq!(
        fs::read_to_string(journal.join(STAGED_DIR).join("config/x.json")).unwrap(),
        "kept"
    );
}

#[test]
fn immutable_uris_name_the_same_file() {
    let cases = [
        (
            r"C:\Users\A B\OxiTide Preview\local.db",
            Some("file:///C:/Users/A%20B/OxiTide%20Preview/local.db?immutable=1"),
        ),
        (
            r"\\?\C:\Data\library.db",
            Some("file:///C:/Data/library.db?immutable=1"),
        ),
        (
            r"\\server\share\Roaming\library.db",
            Some("file:////server/share/Roaming/library.db?immutable=1"),
        ),
        (
            r"\\?\UNC\server\share\library.db",
            Some("file:////server/share/library.db?immutable=1"),
        ),
        (
            "/home/a/.config/oxitidepreview/local.db",
            Some("file:///home/a/.config/oxitidepreview/local.db?immutable=1"),
        ),
        (
            "/tmp/a#b?c%d",
            Some("file:///tmp/a%23b%3Fc%25d?immutable=1"),
        ),
        ("relative/local.db", None),
    ];
    for (path, uri) in cases {
        assert_eq!(immutable_uri(Path::new(path)).as_deref(), uri, "{path}");
    }
}

#[test]
fn reasons_never_quote_a_file() {
    assert_eq!(
        fixed_reason("unsupported version 7".into()),
        "unsupported version 7"
    );
    for quoted in [
        "unsupported version 7 near \"secret\"",
        "expected value at line 1 column 2: \"title\"",
        "unsupported version ",
    ] {
        assert_eq!(fixed_reason(quoted.into()), UNREADABLE, "{quoted}");
    }
}
