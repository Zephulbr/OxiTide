//! Every test runs on a temporary root built from fixture files shaped like
//! the real 1.x files (the shapes the modules' legacy-read tests use). No real
//! id, token or data folder is ever read or written.

use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// 2026-11-29T22:13:20Z.
pub(super) const NOW_SECS: u64 = 1_795_990_400;
pub(super) const DATE: &str = "2026-11-29";
pub(super) const COVER: &str = "660f113b-e63f-4c2b-a021-33350ca6948b";
const PLAYLIST: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
pub(super) const ART: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
/// Every 1.x fixture file's modification time (2026-09-21), so a manifest's
/// `mtime` is the same in every root built from them.
pub(super) const V1_MTIME_SECS: u64 = 1_790_000_000;

pub(super) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(NOW_SECS)
}

pub(super) fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

/// A temporary folder, removed when the test ends.
pub(super) struct Temp(PathBuf);

impl Temp {
    pub(super) fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-migrate-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) const CONFIG_TOML: &str = "[remote]\nenabled = true\nport = 47820\n\n\
     [hotkeys]\nplay_pause = \"Ctrl+Alt+KeyP\"\n\n\
     [cache]\ndir = \"D:\\\\oxitide-cache\"\nmax_size_mb = 4096\n\n\
     [integrations]\nsmtc = false\ndiscord = true\n\n\
     [scrobbling]\nlastfm_enabled = true\nlistenbrainz_enabled = true\n\
     lastfm_api_key = \"user-key\"\n\n\
     [audio]\noutput_device = \"{0.0.0.00000000}.{dac}\"\n\n\
     [audio.devices.\"{0.0.0.00000000}.{dac}\"]\nmode = \"exclusive\"\nnickname = \"Desk DAC\"\n\n\
     [ui]\ndensity = \"compact\"\n\n\
     [history]\nmax_entries = 42\n";

/// A version 1 session as 0.4 wrote it: bare-number ids, `{ id, name }` links.
pub(super) fn session_v1() -> String {
    format!(
        r#"{{"version":1,"queue":[{{"track_id":101,"title":"T","artist":"A","album":"B","duration_secs":3,"cover":"{COVER}","artist_refs":[{{"id":7,"name":"A"}}],"album_id":8}},{{"track_id":102,"title":"U","artist":"A","album":"B","duration_secs":4,"cover":null}}],"current_index":1,"position_ms":4200,"shuffle":false,"repeat":"off","play_source":"{PLAYLIST}","play_from":{{"kind":"album","name":"B","route":null,"track_ids":[101,102]}},"saved_at":1700000000}}"#
    )
}

/// What 1.0's versioning step writes (version 2), parked for an account.
fn parked_v2() -> String {
    format!(
        r#"{{"version":2,"queue":[{{"track_id":"tidal:101","title":"T","artist":"A","album":"B","duration_secs":3,"cover":"{COVER}","artist_refs":[{{"ref":"tidal:7","name":"A"}}],"album_id":"tidal:8"}}],"current_index":0,"position_ms":0,"shuffle":false,"repeat":"off","play_source":"{PLAYLIST}","play_from":{{"kind":"playlist","name":"P","route":null,"track_ids":[101]}},"saved_at":1700000000,"owner":1}}"#
    )
}

/// A pre-versioning line (bare numbers, a URL cover) and a 1.0 line.
pub(super) fn history() -> String {
    format!(
        "{}\n{}\n",
        r#"{"track_id":12,"title":"T12","artist":"A","album":"B","duration_secs":200,"cover":"https://images.tidal.com/x/y.jpg","started_at":1,"listened_ms":1000,"completed":true,"artist_refs":[{"id":56,"name":"A"}],"album_id":34}"#,
        format_args!(
            r#"{{"version":1,"track_id":"tidal:13","title":"T13","artist":"A","album":"B","duration_secs":200,"cover":"{COVER}","started_at":2,"listened_ms":40000,"completed":true,"artist_refs":[{{"ref":"tidal:56","name":"A"}}],"album_id":"tidal:34"}}"#
        )
    )
}

pub(super) const FLAGS: &str =
    r#"{"version":1,"tracks":{"5":{"explicit":true,"ai":false,"fetched_at":9}}}"#;

pub(super) fn lyrics() -> String {
    serde_json::json!({
        "tracks": {
            "7": {
                "fetched_at": 1,
                "lyrics": {
                    "track_id": 7,
                    "source": "tidal",
                    "synced": true,
                    "rtl": false,
                    "lines": [{ "time_ms": 1, "text": "la", "words": [] }]
                }
            }
        }
    })
    .to_string()
}

pub(super) fn palettes() -> String {
    serde_json::json!({
        "version": 6,
        "palettes": {
            format!("dark|{ART}"): {
                "primary": "#aaaaaa", "on_primary": "#000000", "secondary": "#111111",
                "tertiary": "#222222", "backdrop": "#333333", "ceiling_l": 0.5, "fetched_at": 3
            }
        }
    })
    .to_string()
}

/// The 1.x config folder's files, relative to it.
pub(super) fn v1_files() -> Vec<(&'static str, String)> {
    vec![
        ("config.toml", CONFIG_TOML.to_string()),
        ("session.json", session_v1()),
        ("session.parked.json", parked_v2()),
        ("history.jsonl", history()),
        ("device_caps.json", r#"{"played":{}}"#.to_string()),
        ("remote.json", r#"{"version":1,"devices":[]}"#.to_string()),
        (
            "tidal_session.json",
            r#"{"countryCode":"US","userId":1}"#.to_string(),
        ),
        (
            "tidal-scheme.reg",
            "Windows Registry Editor Version 5.00\r\n".to_string(),
        ),
        // A leftover of a crashed 1.x save: data the app never reads, kept.
        ("config.toml.tmp", "[ui]\n".to_string()),
        ("cache/track_flags.json", FLAGS.to_string()),
        ("cache/lyrics.json", lyrics()),
        ("cache/palettes.json", palettes()),
        (
            "cache/album_dates.json",
            r#"{"version":1,"albums":{}}"#.to_string(),
        ),
    ]
}

/// The audio cache in its default place: never copied, never touched.
pub(super) const AUDIO: &[(&str, &str)] = &[
    ("cache/77646170-lossless-0000000000009f3c.fmp4", "audio"),
    ("cache/77646170-lossless-0000000000009f3c.fmp4.meta", "plan"),
    ("cache/77646171-lossless-0000000000000001.fmp4.part", "part"),
];

pub(super) fn write(path: &Path, text: &str) {
    write_bytes(path, text.as_bytes());
}

pub(super) fn write_bytes(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// `write`, then the file's modification time set to `secs`.
pub(super) fn write_at(path: &Path, text: &str, secs: u64) {
    write(path, text);
    set_mtime(path, secs);
}

pub(super) fn set_mtime(path: &Path, secs: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at(secs))
        .unwrap();
}

/// The 1.x files, the audio cache and a log, as in a real 1.x data root.
pub(super) fn fill_v1(root: &Path) {
    let config = config_dir(root);
    for (name, text) in v1_files() {
        write_at(&under(&config, name), &text, V1_MTIME_SECS);
    }
    for (name, text) in AUDIO {
        write(&under(&config, name), text);
    }
    // In the data root on both systems (Linux's is the config folder).
    write(&root.join("logs/oxitide.2026-11-12.log"), "log");
}

fn v1_root(tag: &str) -> Temp {
    let root = Temp::new(tag);
    fill_v1(root.path());
    root
}

pub(super) fn backup_dir(root: &Path, suffix: &str) -> PathBuf {
    root.join(format!("{BACKUP_PREFIX}{DATE}{suffix}"))
}

pub(super) fn shown(root: &Path, name: &str) -> String {
    relative(root, &under(&config_dir(root), name))
}

/// Every file under `dir`, relative with `/`, and its bytes.
pub(super) fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name() == Some(std::ffi::OsStr::new(LOCK_FILE)) {
                // Windows locks are mandatory: a held lock cannot be read. The
                // file is always empty.
                assert_eq!(fs::metadata(&path).unwrap().len(), 0);
                found.insert(relative(dir, &path), Vec::new());
            } else {
                found.insert(relative(dir, &path), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// A root's files as a run's result is judged: a migrated file by the data it
/// reads as, another JSON file by its value (the maps' order is not fixed), a
/// database by its rows, the marker and the manifests without their absolute
/// paths, everything else by its bytes.
pub(super) fn normalized(root: &Path) -> BTreeMap<String, serde_json::Value> {
    let migrated: BTreeMap<String, Kind> = MIGRATED
        .iter()
        .map(|(name, kind)| (shown(root, name), *kind))
        .collect();
    let leaf = |dir: String| {
        Path::new(&dir)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    snapshot(root)
        .into_iter()
        .map(|(path, bytes)| {
            let value = if path == MARKER_FILE {
                let mut marker: Marker = serde_json::from_slice(&bytes).unwrap();
                marker.backup_dir = marker.backup_dir.map(leaf);
                marker.preview_root = marker.preview_root.map(leaf);
                serde_json::to_value(marker).unwrap()
            } else if path.starts_with(BACKUP_PREFIX) && path.ends_with(MANIFEST_FILE) {
                let manifest: Manifest = serde_json::from_slice(&bytes).unwrap();
                serde_json::to_value(manifest.files).unwrap()
            } else if let Some(kind) = migrated.get(&path) {
                decode(*kind, &bytes).unwrap().data
            } else if path.ends_with(".db") {
                db_rows(&under(root, &path))
            } else if path.ends_with(".json") {
                serde_json::from_slice(&bytes)
                    .unwrap_or_else(|_| serde_json::Value::String(hex(&Sha256::digest(&bytes))))
            } else {
                serde_json::Value::String(hex(&Sha256::digest(&bytes)))
            };
            (path, value)
        })
        .collect()
}

/// Every table's rows (sorted) and the schema version, read through an
/// `immutable` connection, which never writes beside the file.
pub(super) fn db_rows(path: &Path) -> serde_json::Value {
    use oxitide_local::db::rusqlite::{types::ValueRef, Connection, OpenFlags};
    let uri = adopt::immutable_uri(path).unwrap();
    let connection = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap();
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let mut tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables.retain(|name| !name.starts_with("sqlite_"));
    let mut out = serde_json::Map::new();
    out.insert("user_version".into(), version.into());
    for table in tables {
        let mut statement = connection
            .prepare(&format!("SELECT * FROM \"{table}\""))
            .unwrap();
        let columns = statement.column_count();
        let mut rows: Vec<String> = statement
            .query_map([], |row| {
                let cells: Vec<String> = (0..columns)
                    .map(|i| match row.get_ref(i).unwrap() {
                        ValueRef::Null => "null".to_string(),
                        ValueRef::Integer(n) => n.to_string(),
                        ValueRef::Real(n) => n.to_string(),
                        ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                        ValueRef::Blob(blob) => hex(blob),
                    })
                    .collect();
                Ok(cells.join("|"))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort();
        out.insert(table, rows.into());
    }
    serde_json::Value::Object(out)
}

/// A clean run's result, to compare re-runs against.
fn reference() -> BTreeMap<String, serde_json::Value> {
    let root = v1_root("reference");
    run_if_needed(root.path(), None, now()).unwrap().unwrap();
    normalized(root.path())
}

pub(super) fn json_of(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

pub(super) fn marker_of(root: &Path) -> Marker {
    serde_json::from_slice(&fs::read(root.join(MARKER_FILE)).unwrap()).unwrap()
}

pub(super) fn backups(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(BACKUP_PREFIX))
        .collect();
    names.sort();
    names
}

fn sha_of(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

pub(super) fn io_error(text: &str) -> io::Error {
    io::Error::other(text.to_string())
}

#[test]
fn the_fixed_clock_is_the_date_the_tests_expect() {
    assert_eq!(rfc3339_utc(now()), format!("{DATE}T22:13:20Z"));
    assert_eq!(utc_date(now()), DATE);
}

#[test]
fn a_fresh_install_writes_fresh_and_nothing_else() {
    let root = Temp::new("fresh");
    let report = run_if_needed(root.path(), None, now()).unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Fresh);
    assert_eq!(report.marker.backup_dir, None);
    assert!(report.marker.files.is_empty());
    assert_eq!(marker_of(root.path()), report.marker);
    assert_eq!(
        snapshot(root.path()).into_keys().collect::<Vec<_>>(),
        vec![MARKER_FILE.to_string()]
    );
    assert_eq!(notice_for(None, Some(root.path())), None);

    // A missing root is a fresh install too, and so is one with logs only.
    let parent = Temp::new("fresh-missing");
    let missing = parent.path().join("OxiTide");
    let report = run_if_needed(&missing, None, now()).unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Fresh);
    let logs = Temp::new("fresh-logs");
    write(&logs.path().join("logs/oxitide.2026-11-12.log"), "log");
    let report = run_if_needed(logs.path(), None, now()).unwrap().unwrap();
    assert_eq!(report.marker.outcome, Outcome::Fresh);
    assert_eq!(backups(logs.path()), Vec::<String>::new());
}

#[test]
fn a_full_1x_root_is_backed_up_and_migrated() {
    let root = v1_root("full");
    let root = root.path();
    let config = config_dir(root);
    let before = snapshot(root);

    let report = run_if_needed(root, None, now()).unwrap().unwrap();

    // The marker.
    let marker = &report.marker;
    assert_eq!(report.marker_path, root.join(MARKER_FILE));
    assert_eq!(marker_of(root), *marker);
    assert_eq!(marker.version, MARKER_VERSION);
    assert_eq!(marker.outcome, Outcome::Migrated);
    assert_eq!(marker.at, format!("{DATE}T22:13:20Z"));
    assert_eq!(
        marker.backup_dir.as_deref(),
        Some(backup_dir(root, "").display().to_string().as_str())
    );
    assert_eq!(marker.preview_root, None);
    assert_eq!(marker.since, None);
    assert_eq!(marker.dismissed_at, None);
    assert_eq!(
        marker.files,
        MIGRATED
            .iter()
            .map(|(name, _)| shown(root, name))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        marker.kept,
        [
            "device_caps.json",
            "remote.json",
            "tidal_session.json",
            "tidal-scheme.reg",
            "cache/album_dates.json"
        ]
        .iter()
        .map(|name| shown(root, name))
        .collect::<Vec<_>>()
    );
    assert!(marker.skipped.is_empty());

    // The backup: every 1.x file, byte for byte, and its manifest; not the
    // audio cache or the logs.
    let backup = backup_dir(root, "");
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(backup.join(MANIFEST_FILE)).unwrap()).unwrap();
    assert_eq!(manifest.version, MANIFEST_VERSION);
    assert_eq!(manifest.from, config.display().to_string());
    assert_eq!(manifest.created_at, format!("{DATE}T22:13:20Z"));
    assert!(manifest.excluded >= AUDIO.len() as u64, "{manifest:?}");
    let mut expected: Vec<ManifestEntry> = v1_files()
        .into_iter()
        .map(|(name, text)| ManifestEntry {
            path: name.to_string(),
            size: text.len() as u64,
            sha256: sha_of(&text),
            // The original's time, not the copy's (T60, M7-D4).
            mtime: Some(V1_MTIME_SECS * 1000),
        })
        .collect();
    expected.sort_by(|a, b| a.path.cmp(&b.path));
    let mut listed = manifest.files.clone();
    listed.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(listed, expected);
    for (name, text) in v1_files() {
        assert_eq!(
            fs::read_to_string(under(&backup, name)).unwrap(),
            text,
            "{name}"
        );
    }
    let mut in_backup: Vec<String> = snapshot(&backup).into_keys().collect();
    in_backup.retain(|path| path != MANIFEST_FILE);
    in_backup.sort();
    assert_eq!(
        in_backup,
        expected
            .iter()
            .map(|entry| entry.path.clone())
            .collect::<Vec<_>>(),
        "the backup holds the 1.x files and nothing else"
    );
    for (name, _) in AUDIO {
        assert!(!under(&backup, name).exists(), "{name} was copied");
    }
    assert!(!backup.join("logs").exists());
    assert_eq!(backups(root), vec![format!("{BACKUP_PREFIX}{DATE}")]);

    // Every migrated file is 2.0-shaped: refs, versions, the same data.
    let session = json_of(&config.join("session.json"));
    assert_eq!(session["version"], 2);
    assert_eq!(session["queue"][0]["track_id"], "tidal:101");
    assert_eq!(session["queue"][0]["artist_refs"][0]["ref"], "tidal:7");
    assert_eq!(session["queue"][0]["album_id"], "tidal:8");
    assert_eq!(session["queue"][0]["cover"], format!("tidal:{COVER}"));
    assert_eq!(session["queue"][1]["track_id"], "tidal:102");
    assert_eq!(session["play_source"], format!("tidal:{PLAYLIST}"));
    assert_eq!(
        session["play_from"]["track_ids"],
        serde_json::json!(["tidal:101", "tidal:102"])
    );
    assert_eq!(session["position_ms"], 4200);
    let parked = json_of(&config.join("session.parked.json"));
    assert_eq!(parked["version"], 2);
    assert_eq!(parked["owner"], 1);
    assert_eq!(parked["play_source"], format!("tidal:{PLAYLIST}"));
    assert_eq!(
        parked["play_from"]["track_ids"],
        serde_json::json!(["tidal:101"])
    );

    let history_text = fs::read_to_string(config.join("history.jsonl")).unwrap();
    let lines: Vec<serde_json::Value> = history_text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(history_text.ends_with('\n'));
    assert_eq!(lines[0]["version"], 1);
    assert_eq!(lines[0]["track_id"], "tidal:12");
    assert_eq!(lines[0]["album_id"], "tidal:34");
    assert_eq!(lines[0]["artist_refs"][0]["ref"], "tidal:56");
    assert_eq!(lines[0]["cover"], "url:https://images.tidal.com/x/y.jpg");
    assert_eq!(lines[1]["track_id"], "tidal:13");
    assert_eq!(lines[1]["cover"], format!("tidal:{COVER}"));

    let flags = json_of(&config.join("cache/track_flags.json"));
    assert_eq!(flags["version"], 1);
    assert_eq!(flags["tracks"]["tidal:5"]["explicit"], true);
    assert_eq!(flags["tracks"]["tidal:5"]["fetched_at"], 9);
    assert!(flags["tracks"].get("5").is_none());
    let lyrics = json_of(&config.join("cache/lyrics.json"));
    assert_eq!(lyrics["tracks"]["tidal:7"]["lyrics"]["track_id"], "tidal:7");
    assert_eq!(
        lyrics["tracks"]["tidal:7"]["lyrics"]["lines"][0]["text"],
        "la"
    );
    assert!(lyrics["tracks"].get("7").is_none());
    let palettes = json_of(&config.join("cache/palettes.json"));
    assert_eq!(palettes["version"], 6);
    assert_eq!(
        palettes["palettes"][format!("dark|tidal:{ART}")]["primary"],
        "#aaaaaa"
    );

    // The settings stay the user's own (a migration resets nothing).
    let migrated =
        crate::config::Config::parse(&fs::read_to_string(config.join("config.toml")).unwrap())
            .unwrap();
    assert_eq!(migrated, crate::config::Config::parse(CONFIG_TOML).unwrap());
    assert!(migrated.remote.enabled);
    assert_eq!(migrated.hotkeys.play_pause, "Ctrl+Alt+KeyP");
    assert!(migrated.scrobbling.lastfm_enabled);
    assert!(migrated.integrations.discord);
    assert_eq!(migrated.cache.dir, "D:\\oxitide-cache");

    // Contents otherwise equal: each file reads as its 1.x original did.
    for (name, kind) in MIGRATED {
        let text = v1_files()
            .into_iter()
            .find(|(file, _)| file == name)
            .unwrap()
            .1;
        assert_eq!(
            decode(*kind, &fs::read(under(&config, name)).unwrap())
                .unwrap()
                .data,
            decode(*kind, text.as_bytes()).unwrap().data,
            "{name}"
        );
    }

    // Everything else in the root is byte for byte as it was.
    let after = snapshot(root);
    let migrated_paths: Vec<String> = MIGRATED.iter().map(|(name, _)| shown(root, name)).collect();
    for (path, bytes) in &before {
        if migrated_paths.contains(path) {
            continue;
        }
        assert_eq!(after.get(path), Some(bytes), "{path} changed");
    }
    for path in after.keys() {
        assert!(!path.ends_with(TMP_SUFFIX), "left a temp file: {path}");
        assert!(
            !path.contains(PARTIAL_SUFFIX),
            "left a partial backup: {path}"
        );
    }
}

#[test]
fn a_file_that_does_not_read_is_left_and_listed() {
    let root = v1_root("unreadable");
    let root = root.path();
    let config = config_dir(root);
    write(&config.join("session.json"), "{\"queue\": [");
    let history = format!("{}not a record\n", history());
    write(&config.join("history.jsonl"), &history);
    // A palette cache of an older version does not read either.
    write(
        &config.join("cache/palettes.json"),
        r#"{"version":5,"palettes":{}}"#,
    );

    let report = run_if_needed(root, None, now()).unwrap().unwrap();

    let skipped: Vec<(String, String)> = report
        .marker
        .skipped
        .iter()
        .map(|file| (file.file.clone(), file.reason.clone()))
        .collect();
    assert_eq!(
        skipped,
        vec![
            (shown(root, "session.json"), "did not read".to_string()),
            (
                shown(root, "history.jsonl"),
                "line 3 did not read".to_string()
            ),
            (
                shown(root, "cache/palettes.json"),
                "did not read".to_string()
            ),
        ]
    );
    assert_eq!(
        fs::read_to_string(config.join("session.json")).unwrap(),
        "{\"queue\": ["
    );
    assert_eq!(
        fs::read_to_string(config.join("history.jsonl")).unwrap(),
        history
    );
    assert_eq!(
        fs::read_to_string(config.join("cache/palettes.json")).unwrap(),
        r#"{"version":5,"palettes":{}}"#
    );
    // The others were migrated.
    assert_eq!(
        json_of(&config.join("session.parked.json"))["queue"][0]["track_id"],
        "tidal:101"
    );
    assert!(!report.marker.files.contains(&shown(root, "session.json")));
    let notice = notice_for(None, Some(root)).unwrap();
    assert_eq!(notice.outcome, NoticeOutcome::Migrated);
    assert_eq!(
        notice.skipped,
        skipped
            .into_iter()
            .map(|(file, _)| file)
            .collect::<Vec<_>>()
    );

    // A re-run after a crash would find the skipped files as they were.
    let manifest = verify_backup(&backup_dir(root, "")).unwrap();
    assert!(consistent(&config, &backup_dir(root, ""), &manifest).unwrap());
}

#[test]
fn a_failed_backup_stops_everything_and_leaves_the_root_byte_identical() {
    // A copy that fails part-way (a read or write error).
    let root = v1_root("backup-fails");
    let before = snapshot(root.path());
    let copied = AtomicUsize::new(0);
    let hook = |step: &Step| {
        if matches!(step, Step::BackupFile(_)) && copied.fetch_add(1, Ordering::SeqCst) == 2 {
            return Err(io_error("disk full"));
        }
        Ok(())
    };
    let error = run_with(root.path(), None, now(), &hook).unwrap_err();
    assert!(error.message.contains("disk full"), "{error}");
    assert_eq!(error.backup_dir, None);
    let mut after = snapshot(root.path());
    // The lock file is the one thing a run leaves (empty, in the data root).
    assert_eq!(after.remove(LOCK_FILE), Some(Vec::new()));
    assert_eq!(after, before);

    // A copy that does not read back as the manifest says.
    let root = v1_root("backup-mismatch");
    let before = snapshot(root.path());
    let partial = root
        .path()
        .join(format!("{BACKUP_PREFIX}{DATE}{PARTIAL_SUFFIX}"));
    let hook = |step: &Step| {
        if *step == Step::ManifestWritten {
            fs::write(partial.join("config.toml"), "changed")?;
        }
        Ok(())
    };
    let error = run_with(root.path(), None, now(), &hook).unwrap_err();
    assert!(error.message.contains("config.toml"), "{error}");
    assert_eq!(error.backup_dir, None);
    let mut after = snapshot(root.path());
    assert_eq!(after.remove(LOCK_FILE), Some(Vec::new()));
    assert_eq!(after, before);
    assert!(!root.path().join(MARKER_FILE).exists());

    // The next start tries again, under the same name.
    run_if_needed(root.path(), None, now()).unwrap().unwrap();
    assert_eq!(backups(root.path()), vec![format!("{BACKUP_PREFIX}{DATE}")]);
    assert_eq!(normalized(root.path()), reference());
}

/// A crash (the process stopping, nothing cleaned up) after any step leaves
/// a root the app reads as the 1.x data, and the next start ends exactly where
/// an uninterrupted run does: one backup, the same files.
#[test]
fn a_crash_after_any_step_re_runs_to_the_same_root() {
    let expected = reference();
    let steps = {
        let root = v1_root("steps");
        let seen = Mutex::new(Vec::new());
        let hook = |step: &Step| {
            seen.lock().unwrap().push(step.clone());
            Ok(())
        };
        run_with(root.path(), None, now(), &hook).unwrap().unwrap();
        seen.into_inner().unwrap()
    };
    assert!(steps.contains(&Step::BackupComplete), "{steps:?}");
    assert!(steps.contains(&Step::BeforeMarker), "{steps:?}");
    assert!(
        steps
            .iter()
            .filter(|step| matches!(step, Step::TempWritten(_)))
            .count()
            == MIGRATED.len() + 1,
        "{steps:?}"
    );

    for (index, step) in steps.iter().enumerate() {
        let root = v1_root("crash");
        let passed = AtomicUsize::new(0);
        let hook = |_: &Step| {
            if passed.fetch_add(1, Ordering::SeqCst) == index {
                // Unwinding without the panic hook: a crash, no cleanup runs.
                std::panic::resume_unwind(Box::new("injected crash"));
            }
            Ok(())
        };
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_with(root.path(), None, now(), &hook)
        }));
        assert!(crashed.is_err(), "no crash at {step:?}");
        assert!(!root.path().join(MARKER_FILE).exists(), "{step:?}");

        // What the app starts on reads as the 1.x data did.
        let config = config_dir(root.path());
        for (name, kind) in MIGRATED {
            let original = v1_files()
                .into_iter()
                .find(|(file, _)| file == name)
                .unwrap()
                .1;
            assert_eq!(
                decode(*kind, &fs::read(under(&config, name)).unwrap())
                    .unwrap()
                    .data,
                decode(*kind, original.as_bytes()).unwrap().data,
                "{name} after a crash at {step:?}"
            );
        }

        run_if_needed(root.path(), None, now()).unwrap().unwrap();
        assert_eq!(
            normalized(root.path()),
            expected,
            "after a crash at {step:?}"
        );
    }
}

#[test]
fn a_failure_after_the_backup_reuses_it_on_the_next_start() {
    let root = v1_root("reuse");
    let session = shown(root.path(), "session.json");
    let hook = |step: &Step| match step {
        Step::Migrated(file) if *file == session => Err(io_error("write failed")),
        _ => Ok(()),
    };
    let error = run_with(root.path(), None, now(), &hook).unwrap_err();
    assert_eq!(error.backup_dir, Some(backup_dir(root.path(), "")));
    assert!(!root.path().join(MARKER_FILE).exists());
    assert_eq!(
        startup(false, || Some((root.path().to_path_buf(), None)), now()),
        None,
        "the next start finishes"
    );
    assert_eq!(backups(root.path()), vec![format!("{BACKUP_PREFIX}{DATE}")]);
    assert_eq!(normalized(root.path()), reference());
}

/// After a failed run the app starts on the root and writes to it; the next
/// start must not put the backup's older files back over those writes.
#[test]
fn a_root_changed_after_a_failed_run_gets_a_new_backup() {
    let root = v1_root("changed");
    let config = config_dir(root.path());
    let first = shown(root.path(), "config.toml");
    let hook = |step: &Step| match step {
        Step::Migrated(file) if *file == first => Err(io_error("write failed")),
        _ => Ok(()),
    };
    run_with(root.path(), None, now(), &hook).unwrap_err();
    let first_backup = snapshot(&backup_dir(root.path(), ""));

    // The app played a track and saved its queue.
    let mut records = crate::history::parse_file(&history()).unwrap();
    let mut played = records[1].clone();
    played.started_at = 99;
    records.push(played);
    fs::write(
        config.join("history.jsonl"),
        crate::history::encode_file(&records).unwrap(),
    )
    .unwrap();
    let mut session = crate::session::parse(&session_v1()).unwrap();
    session.position_ms = 99_000;
    fs::write(
        config.join("session.json"),
        crate::session::encode(&session).unwrap(),
    )
    .unwrap();

    let report = run_if_needed(root.path(), None, now()).unwrap().unwrap();
    assert_eq!(
        report.marker.backup_dir,
        Some(backup_dir(root.path(), "-2").display().to_string())
    );
    assert_eq!(
        snapshot(&backup_dir(root.path(), "")),
        first_backup,
        "the first backup is never changed"
    );
    let history = fs::read_to_string(config.join("history.jsonl")).unwrap();
    assert_eq!(crate::history::parse_file(&history).unwrap(), records);
    let migrated =
        crate::session::parse(&fs::read_to_string(config.join("session.json")).unwrap()).unwrap();
    assert_eq!(migrated, session);
}

#[test]
fn a_damaged_complete_backup_is_kept_and_a_new_one_taken() {
    let root = v1_root("damaged");
    let hook = |step: &Step| match step {
        Step::BackupComplete => Err(io_error("stopped")),
        _ => Ok(()),
    };
    run_with(root.path(), None, now(), &hook).unwrap_err();
    let first = backup_dir(root.path(), "");
    fs::write(first.join("config.toml"), "damaged").unwrap();
    let damaged = snapshot(&first);

    let report = run_if_needed(root.path(), None, now()).unwrap().unwrap();
    assert_eq!(
        report.marker.backup_dir,
        Some(backup_dir(root.path(), "-2").display().to_string())
    );
    assert_eq!(snapshot(&first), damaged, "a backup is never overwritten");
    assert_eq!(
        crate::config::Config::parse(
            &fs::read_to_string(config_dir(root.path()).join("config.toml")).unwrap()
        )
        .unwrap(),
        crate::config::Config::parse(CONFIG_TOML).unwrap()
    );
}

#[test]
fn a_second_run_does_nothing() {
    let root = v1_root("twice");
    run_if_needed(root.path(), None, now()).unwrap().unwrap();
    let done = snapshot(root.path());
    assert_eq!(run_if_needed(root.path(), None, now()).unwrap(), None);
    assert_eq!(snapshot(root.path()), done);

    // Even when the marker does not read: its presence is what counts.
    fs::write(root.path().join(MARKER_FILE), "not json").unwrap();
    let done = snapshot(root.path());
    assert_eq!(run_if_needed(root.path(), None, now()).unwrap(), None);
    assert_eq!(snapshot(root.path()), done);
}

#[test]
fn the_preview_identity_never_runs_it() {
    assert_eq!(
        startup(
            true,
            || panic!("a preview build must not even look for the roots"),
            now()
        ),
        None
    );
    // The release identity runs through to the root it is given.
    let root = Temp::new("identity");
    assert_eq!(
        startup(false, || Some((root.path().to_path_buf(), None)), now()),
        None
    );
    assert_eq!(marker_of(root.path()).outcome, Outcome::Fresh);
    // No data root: nothing to do, and no failure to report.
    assert_eq!(startup(false, || None, now()), None);
}

/// Without `import.json` a folder is not a preview root to adopt (startup only
/// passes one that has it): it is recorded, never read or written.
#[test]
fn a_preview_root_without_an_import_marker_is_recorded_and_left_alone() {
    let root = v1_root("with-preview");
    let preview = Temp::new("preview");
    write(
        &config_dir(preview.path()).join("session.json"),
        "preview-session",
    );
    let before = snapshot(preview.path());

    let report = run_if_needed(root.path(), Some(preview.path()), now())
        .unwrap()
        .unwrap();

    assert_eq!(report.marker.outcome, Outcome::Migrated);
    assert_eq!(
        report.marker.preview_root,
        Some(preview.path().display().to_string())
    );
    assert_eq!(report.marker.since, None);
    assert_eq!(snapshot(preview.path()), before);
    assert_eq!(
        json_of(&config_dir(root.path()).join("session.json"))["version"],
        2
    );
}

#[test]
fn another_process_holding_the_lock_is_left_to_it() {
    let root = v1_root("locked");
    let held = try_lock(root.path()).unwrap().expect("the lock");
    let before = snapshot(root.path());
    assert_eq!(run_if_needed(root.path(), None, now()).unwrap(), None);
    assert_eq!(snapshot(root.path()), before);
    drop(held);
    run_if_needed(root.path(), None, now()).unwrap().unwrap();
    assert_eq!(normalized(root.path()), reference());
}

#[test]
fn backup_names_parse_and_sort_oldest_first() {
    assert_eq!(
        parse_backup_name("config.v1-backup-2026-11-29"),
        Some(("2026-11-29".to_string(), 1))
    );
    assert_eq!(
        parse_backup_name("config.v1-backup-2026-11-29-12"),
        Some(("2026-11-29".to_string(), 12))
    );
    for bad in [
        "config.v1-backup-2026-11-29-1",
        "config.v1-backup-2026-11-29-02",
        "config.v1-backup-2026-11-29-",
        "config.v1-backup-2026-11-29.partial",
        "config.v1-backup-20261129",
        "config.v1-backup-",
        "backups",
    ] {
        assert_eq!(parse_backup_name(bad), None, "{bad}");
    }

    let root = Temp::new("names");
    for name in [
        "config.v1-backup-2026-11-30",
        "config.v1-backup-2026-11-29-10",
        "config.v1-backup-2026-11-29-2",
        "config.v1-backup-2026-11-29",
    ] {
        write(&root.path().join(name).join(MANIFEST_FILE), "{}");
    }
    // Without a manifest a folder is not a complete backup.
    fs::create_dir_all(root.path().join("config.v1-backup-2026-11-28")).unwrap();
    let names: Vec<String> = complete_backups(root.path())
        .unwrap()
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "config.v1-backup-2026-11-29",
            "config.v1-backup-2026-11-29-2",
            "config.v1-backup-2026-11-29-10",
            "config.v1-backup-2026-11-30"
        ]
    );
}

#[test]
fn the_backup_leaves_out_the_audio_cache_logs_and_its_own_files() {
    assert!(excluded(&["cache", "1-lossless-00.fmp4"], false));
    assert!(excluded(&["cache", "1-lossless-00.fmp4.meta"], false));
    assert!(excluded(&["cache", "1-lossless-00.fmp4.part"], false));
    assert!(excluded(&["audio", ".oxitide-probe-42"], false));
    assert!(excluded(&["x.fmp4"], false));
    assert!(excluded(&["cache", "art"], true));
    assert!(excluded(&["logs"], true));
    assert!(excluded(&["config.v1-backup-2026-11-29"], true));
    assert!(excluded(&["config.v1-backup-2026-11-29.partial"], true));
    assert!(excluded(&[MARKER_FILE], false));
    assert!(excluded(&["migration.json.migrate.tmp"], false));
    assert!(excluded(&[LOCK_FILE], false));
    // The adoption's journal and its staging (T60).
    assert!(excluded(&["migration.adopt"], true));
    assert!(excluded(&["migration.adopt.partial"], true));
    for (kept, is_dir) in [
        (&["config.toml"][..], false),
        (&["cache", "track_flags.json"], false),
        (&["cache", "art"], false),
        (&["config.toml.tmp"], false),
        (&["library.db"], false),
        (&["logs"], false),
        (&["backups"], true),
        (&["cache"], true),
        (&["other", "logs"], true),
    ] {
        assert!(!excluded(kept, is_dir), "{kept:?}");
    }
}

#[test]
fn the_notice_reports_each_outcome_and_dismissal_is_stored() {
    // A failed run: from memory, with the backup when it completed.
    let failure = Failure {
        backup_dir: Some("C:/x/config.v1-backup-2026-11-29".into()),
    };
    let failed = notice_for(Some(&failure), None).unwrap();
    assert_eq!(
        serde_json::to_value(&failed).unwrap(),
        serde_json::json!({
            "outcome": "failed",
            "backup_dir": "C:/x/config.v1-backup-2026-11-29",
            "since": null,
            "plays_added": 0,
            "skipped": []
        })
    );
    assert_eq!(
        notice_for(Some(&Failure { backup_dir: None }), None)
            .unwrap()
            .backup_dir,
        None
    );
    // Nothing to say without a root or a first run.
    assert_eq!(notice_for(None, None), None);
    let empty = Temp::new("notice-none");
    assert_eq!(notice_for(None, Some(empty.path())), None);
    dismiss_at(empty.path(), now()).unwrap();
    assert!(!empty.path().join(MARKER_FILE).exists());

    // A finished migration.
    let root = v1_root("notice");
    write(&config_dir(root.path()).join("session.json"), "broken");
    run_if_needed(root.path(), None, now()).unwrap().unwrap();
    let notice = notice_for(None, Some(root.path())).unwrap();
    assert_eq!(
        serde_json::to_value(&notice).unwrap(),
        serde_json::json!({
            "outcome": "migrated",
            "backup_dir": backup_dir(root.path(), "").display().to_string(),
            "since": null,
            "plays_added": 0,
            "skipped": [shown(root.path(), "session.json")]
        })
    );

    // Dismissed: stored, everything else kept, and asked again it stays so.
    let before = marker_of(root.path());
    let later = now() + Duration::from_secs(60);
    dismiss_at(root.path(), later).unwrap();
    let after = marker_of(root.path());
    assert_eq!(after.dismissed_at, Some(rfc3339_utc(later)));
    assert_eq!(
        Marker {
            dismissed_at: None,
            ..after.clone()
        },
        before
    );
    assert_eq!(notice_for(None, Some(root.path())), None);
    let stored = fs::read(root.path().join(MARKER_FILE)).unwrap();
    dismiss_at(root.path(), later + Duration::from_secs(60)).unwrap();
    assert_eq!(fs::read(root.path().join(MARKER_FILE)).unwrap(), stored);

    // Adopted (T60 writes it): `since` comes through.
    let adopted = Temp::new("notice-adopted");
    let mut marker = new_marker(
        Outcome::Adopted,
        now(),
        Some("/backup".into()),
        Some("/preview".into()),
    );
    marker.since = Some("2026-11-12T00:00:00Z".into());
    write(
        &adopted.path().join(MARKER_FILE),
        &serde_json::to_string(&marker).unwrap(),
    );
    let notice = notice_for(None, Some(adopted.path())).unwrap();
    assert_eq!(notice.outcome, NoticeOutcome::Adopted);
    assert_eq!(notice.since.as_deref(), Some("2026-11-12T00:00:00Z"));

    // A marker that does not read says nothing, and is never overwritten.
    write(&adopted.path().join(MARKER_FILE), "not json");
    assert_eq!(notice_for(None, Some(adopted.path())), None);
    assert!(dismiss_at(adopted.path(), now()).is_err());
    assert_eq!(
        fs::read_to_string(adopted.path().join(MARKER_FILE)).unwrap(),
        "not json"
    );
}

/// 1.x's going-back gate (`going_back.rs`, 1.2.1) came over in the v1.2.1
/// forward merge, but 2.x never runs it: data this build converts is taken
/// back by 2.0 itself (BK-D5), and the first-run steps here must stay the
/// first thing `main()` does after logging. A later forward merge must not
/// bring the gate's call into 2.x's startup.
#[test]
fn main_never_runs_the_going_back_gate() {
    let main = include_str!("../main.rs");
    let body = &main[main.find("fn main()").expect("fn main")..];
    assert!(
        !body.contains("going_back::"),
        "main() calls the going-back gate"
    );
    let at = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("`{needle}` in main()"))
    };
    let migrate = at("migrate::run_at_startup();");
    assert!(at("init_logging();") < migrate, "logging first");
    assert!(migrate < at("config::config_path()"));
    assert!(migrate < at("Config::load_reporting()"));
}
