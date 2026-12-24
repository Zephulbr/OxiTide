//! First-run import of a copy of the 1.x data root into the preview root
//! (spec `2026-10-17-oxitide-v2-modular-sources-design.md`, V2-D4).
//!
//! The 1.x root is only ever read. A destination file that already exists is
//! never replaced, and every new file lands whole (`<name>.tmp`, then rename).
//! `import.json` records the import point the 2.0 release build later merges
//! newer 1.x history from, plus whatever was left out and why.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use oxitide_audio::output::OutputMode;
use serde::{Deserialize, Serialize};

/// Written once into the preview root; its absence is what starts an import.
pub const MARKER_FILE: &str = "import.json";
pub const MARKER_VERSION: u32 = 1;

/// State files 1.x writes into its config directory.
const CONFIG_FILES: &[&str] = &[
    "config.toml",
    "session.json",
    "session.parked.json",
    "history.jsonl",
    "device_caps.json",
];

/// Caches 1.x writes into its cache directory. Their audio files stay behind.
const CACHE_FILES: &[&str] = &[
    "track_flags.json",
    "palettes.json",
    "lyrics.json",
    "album_dates.json",
];

const SKIP_PRESENT: &str = "already present";
const SKIP_CONFIG_UNPARSEABLE: &str = "config.toml did not parse";
const SKIP_CONFIG_REWRITE: &str = "config.toml could not be rewritten";
const SKIP_NO_COMPLETE_LINE: &str = "no complete line";

/// One source file the import left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFile {
    /// Relative to the data root, with `/` separators.
    pub file: String,
    pub reason: String,
}

/// `import.json`. `imported_at` is the point up to which the 1.x history was
/// copied; the 2.0 release build merges only what 1.x wrote after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportMarker {
    pub version: u32,
    pub imported_at: String,
    pub from: String,
    pub files: Vec<String>,
    #[serde(default)]
    pub skipped: Vec<SkippedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub marker: PathBuf,
    /// Copied files, relative to the data root with `/` separators.
    pub files: Vec<String>,
    pub skipped: Vec<SkippedFile>,
}

/// Import when the destination has no marker yet. `Ok(None)` means an earlier
/// run already imported, so nothing was touched.
pub fn import_if_needed(source: &Path, dest: &Path) -> Result<Option<ImportReport>, String> {
    let marker = dest.join(MARKER_FILE);
    if marker.exists() {
        return Ok(None);
    }
    // Taken before the copies: anything 1.x writes from now on is newer than
    // the marker and is merged (deduplicated) by the 2.0 release build.
    let imported_at = rfc3339_utc(SystemTime::now());
    let mut files = Vec::new();
    let mut skipped = Vec::new();

    for name in CONFIG_FILES {
        let from = config_dir(source).join(name);
        if !from.is_file() {
            continue;
        }
        let to = config_dir(dest).join(name);
        if to.exists() {
            skipped.push(skipped_file(dest, &to, SKIP_PRESENT));
            continue;
        }
        let bytes = if *name == "config.toml" {
            match reset_imported_settings(&fs::read(&from).map_err(|e| named(&from, e))?) {
                Ok(bytes) => bytes,
                Err(reason) => {
                    skipped.push(skipped_file(dest, &to, reason));
                    continue;
                }
            }
        } else if *name == "history.jsonl" {
            // 1.x appends while we read; never copy a line that has no newline
            // yet, or the preview's first append joins the fragment.
            let raw = fs::read(&from).map_err(|e| named(&from, e))?;
            let Some(complete) = complete_lines(&raw) else {
                skipped.push(skipped_file(dest, &to, SKIP_NO_COMPLETE_LINE));
                continue;
            };
            complete.to_vec()
        } else {
            fs::read(&from).map_err(|e| named(&from, e))?
        };
        write_atomic(&to, &bytes).map_err(|e| named(&to, e))?;
        files.push(relative(dest, &to));
    }

    for name in CACHE_FILES {
        let from = cache_dir(source).join(name);
        if !from.is_file() {
            continue;
        }
        let to = cache_dir(dest).join(name);
        if to.exists() {
            skipped.push(skipped_file(dest, &to, SKIP_PRESENT));
            continue;
        }
        let bytes = fs::read(&from).map_err(|e| named(&from, e))?;
        write_atomic(&to, &bytes).map_err(|e| named(&to, e))?;
        files.push(relative(dest, &to));
    }

    let value = ImportMarker {
        version: MARKER_VERSION,
        imported_at,
        from: source.display().to_string(),
        files: files.clone(),
        skipped: skipped.clone(),
    };
    let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    write_atomic(&marker, &bytes).map_err(|e| named(&marker, e))?;
    Ok(Some(ImportReport {
        marker,
        files,
        skipped,
    }))
}

/// Called before anything reads `config.toml`. Failures are logged and never
/// block startup; the missing marker lets the next run try again.
pub fn run_at_startup() {
    // A perf run's own data root starts empty, whatever 1.x has.
    if !crate::identity::IMPORTS_RELEASE_DATA || crate::perf::data_root().is_some() {
        return;
    }
    let (Some(dest), Some(source)) = (
        crate::config::data_root(),
        crate::config::release_data_root(),
    ) else {
        tracing::warn!("1.x data import skipped: no data root available");
        return;
    };
    match import_if_needed(&source, &dest) {
        Ok(Some(report)) => tracing::info!(
            from = %source.display(),
            files = report.files.len(),
            skipped = report.skipped.len(),
            "imported a copy of the 1.x data"
        ),
        Ok(None) => {}
        Err(e) => tracing::warn!("1.x data import failed: {e}"),
    }
}

/// Settings that would make the preview collide with a running 1.x install are
/// reset in the copy; everything that only affects the preview's own files or
/// window is kept. `Err` means the file must not be copied at all: leaving the
/// 1.x text in place would keep exactly the settings this clears.
/// The release build's first run (`migrate/adopt.rs`, M7-D3) undoes exactly
/// these resets; its tests check against this function.
pub(crate) fn reset_imported_settings(text: &[u8]) -> Result<Vec<u8>, &'static str> {
    let source = std::str::from_utf8(text).map_err(|_| SKIP_CONFIG_UNPARSEABLE)?;
    let Ok(mut config) = toml::from_str::<crate::config::Config>(source) else {
        return Err(SKIP_CONFIG_UNPARSEABLE);
    };
    // 1.x's audio cache must not be shared: the preview would evict from it
    // under its own cap and wipe it at exit when `clear_on_exit` is on.
    config.cache.dir.clear();
    // No paired devices were copied, and no listener may start unasked.
    config.remote.enabled = false;
    config.remote.port = crate::identity::REMOTE_DEFAULT_PORT;
    // One process can own a chord.
    config.hotkeys = crate::config::HotkeysConfig::default();
    // Scrobbles go to the same external account; the preview starts clean.
    config.scrobbling.lastfm_enabled = false;
    config.scrobbling.listenbrainz_enabled = false;
    // Discord shows one activity per user; two clients would alternate.
    config.integrations.discord = false;
    // A device in exclusive or ASIO mode cannot also be held by 1.x.
    config.audio.output_device.clear();
    config.audio.exclusive = false;
    for prefs in config.audio.devices.values_mut() {
        prefs.mode = OutputMode::Shared;
    }
    toml::to_string_pretty(&config)
        .map(String::into_bytes)
        .map_err(|_| SKIP_CONFIG_REWRITE)
}

fn skipped_file(root: &Path, path: &Path, reason: &str) -> SkippedFile {
    SkippedFile {
        file: relative(root, path),
        reason: reason.to_string(),
    }
}

/// The bytes through the last newline. `None` when the file holds no complete
/// line yet.
fn complete_lines(bytes: &[u8]) -> Option<&[u8]> {
    let end = bytes.iter().rposition(|byte| *byte == b'\n')? + 1;
    Some(&bytes[..end])
}

fn named(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// The config directory inside a data root: `project/config` on Windows,
/// where `ProjectDirs::config_dir()` appends `config`, and the root itself on
/// Linux.
#[cfg(windows)]
pub(crate) fn config_dir(root: &Path) -> PathBuf {
    root.join("config")
}

#[cfg(not(windows))]
pub(crate) fn config_dir(root: &Path) -> PathBuf {
    root.to_path_buf()
}

pub(crate) fn cache_dir(root: &Path) -> PathBuf {
    config_dir(root).join("cache")
}

pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let path = path.strip_prefix(root).unwrap_or(path);
    path.to_string_lossy().replace('\\', "/")
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Write the whole file under a temporary name, then rename it into place, so
/// a reader never sees a half-written file.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(path);
    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// RFC 3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`), without a date crate.
pub(crate) fn rfc3339_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// The inverse of [`rfc3339_utc`]: `YYYY-MM-DDTHH:MM:SSZ` to Unix seconds, or
/// `None` for any other text. The release build reads `import.json`'s
/// `imported_at` with it (`migrate.rs`).
pub(crate) fn parse_rfc3339_utc(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    for (at, expected) in [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'Z'),
    ] {
        if bytes[at] != expected {
            return None;
        }
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if civil_from_days(days) != (year, month as u32, day as u32) {
        return None;
    }
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// The inverse of [`civil_from_days`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Howard Hinnant's `civil_from_days`: days since 1970-01-01 to y/m/d.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-import-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, name: &str, text: &str) -> PathBuf {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn marker_of(root: &Path) -> ImportMarker {
        let text = fs::read_to_string(root.join(MARKER_FILE)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn copied(root: &Path, dir: PathBuf, name: &str) -> String {
        relative(root, &dir.join(name))
    }

    fn skipped_for(marker: &ImportMarker, file: &str) -> Option<String> {
        marker
            .skipped
            .iter()
            .find(|skipped| skipped.file == file)
            .map(|skipped| skipped.reason.clone())
    }

    /// A 1.x root with every copied file plus the things that must stay behind.
    fn release_root(tag: &str) -> PathBuf {
        let root = temp_root(tag);
        write(
            &config_dir(&root),
            "config.toml",
            "[remote]\nenabled = true\nport = 47820\n\n\
             [hotkeys]\nplay_pause = \"Ctrl+Alt+KeyP\"\n\n\
             [cache]\ndir = \"D:\\\\oxitide-cache\"\nmax_size_mb = 4096\n\n\
             [integrations]\nsmtc = false\ndiscord = true\n\n\
             [scrobbling]\nlastfm_enabled = true\nlistenbrainz_enabled = true\n\
             lastfm_api_key = \"user-key\"\n\n\
             [audio]\noutput_device = \"{0.0.0.00000000}.{dac}\"\n\n\
             [audio.devices.\"{0.0.0.00000000}.{dac}\"]\nmode = \"exclusive\"\nnickname = \"Desk DAC\"\n\n\
             [ui]\ndensity = \"compact\"\n\n\
             [history]\nmax_entries = 42\n",
        );
        write(&config_dir(&root), "session.json", "{\"queue\":[]}");
        write(
            &config_dir(&root),
            "session.parked.json",
            "{\"parked\":true}",
        );
        write(
            &config_dir(&root),
            "history.jsonl",
            "{\"track_id\":1}\n{\"track_id\":2}\n",
        );
        write(&config_dir(&root), "device_caps.json", "{}");
        write(&config_dir(&root), "remote.json", "{\"devices\":[]}");
        write(&config_dir(&root), "tidal_session.json", "{\"userId\":1}");
        write(&config_dir(&root), "tidal-scheme.reg", "registry");
        write(&cache_dir(&root), "track_flags.json", "{}");
        write(&cache_dir(&root), "palettes.json", "{}");
        write(&cache_dir(&root), "lyrics.json", "{}");
        write(&cache_dir(&root), "album_dates.json", "{}");
        write(&cache_dir(&root), "1-lossless.fmp4", "audio");
        write(&root, "logs/oxitide.2026-11-12.log", "log");
        root
    }

    fn all_files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    #[test]
    fn a_fresh_preview_root_gets_a_copy_and_a_marker() {
        let source = release_root("fresh");
        let dest = temp_root("fresh-dest");
        let before: Vec<_> = all_files(&source)
            .into_iter()
            .map(|path| (path.clone(), fs::read(&path).unwrap()))
            .collect();

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        let expected = vec![
            copied(&source, config_dir(&source), "config.toml"),
            copied(&source, config_dir(&source), "session.json"),
            copied(&source, config_dir(&source), "session.parked.json"),
            copied(&source, config_dir(&source), "history.jsonl"),
            copied(&source, config_dir(&source), "device_caps.json"),
            copied(&source, cache_dir(&source), "track_flags.json"),
            copied(&source, cache_dir(&source), "palettes.json"),
            copied(&source, cache_dir(&source), "lyrics.json"),
            copied(&source, cache_dir(&source), "album_dates.json"),
        ];
        assert_eq!(report.files, expected);
        assert!(report.skipped.is_empty());

        // The config copy keeps the look and the user's own keys but drops
        // everything that would collide with a running 1.x install.
        let config = crate::config::Config::load_from(&config_dir(&dest).join("config.toml"));
        assert_eq!(config.cache.dir, "");
        assert_eq!(config.cache.max_size_mb, 4096);
        assert!(!config.remote.enabled);
        assert_eq!(config.remote.port, crate::identity::REMOTE_DEFAULT_PORT);
        assert_eq!(config.hotkeys, crate::config::HotkeysConfig::default());
        assert!(!config.scrobbling.lastfm_enabled);
        assert!(!config.scrobbling.listenbrainz_enabled);
        assert_eq!(config.scrobbling.lastfm_api_key, "user-key");
        assert!(!config.integrations.discord);
        assert!(!config.integrations.smtc);
        assert_eq!(config.audio.output_device, "");
        assert_eq!(
            config.audio.devices["{0.0.0.00000000}.{dac}"].mode,
            OutputMode::Shared
        );
        assert_eq!(
            config.audio.devices["{0.0.0.00000000}.{dac}"].nickname,
            "Desk DAC"
        );
        assert_eq!(config.ui.density, crate::config::Density::Compact);
        assert_eq!(config.history.max_entries, 42);

        for name in [
            "session.json",
            "session.parked.json",
            "history.jsonl",
            "device_caps.json",
        ] {
            assert_eq!(
                fs::read(config_dir(&dest).join(name)).unwrap(),
                fs::read(config_dir(&source).join(name)).unwrap(),
                "{name} differs"
            );
        }
        for name in [
            "track_flags.json",
            "palettes.json",
            "lyrics.json",
            "album_dates.json",
        ] {
            assert_eq!(
                fs::read(cache_dir(&dest).join(name)).unwrap(),
                fs::read(cache_dir(&source).join(name)).unwrap(),
                "{name} differs"
            );
        }
        assert!(report.marker.ends_with(MARKER_FILE));
        let marker = marker_of(&dest);
        assert_eq!(marker.version, 1);
        assert_eq!(marker.from, source.display().to_string());
        assert_eq!(marker.files, expected);
        assert!(marker.skipped.is_empty());
        assert_eq!(marker.imported_at.len(), 20, "{}", marker.imported_at);
        assert!(marker.imported_at.ends_with('Z'));

        // Not copied: pairing secrets, the account session, the registry
        // backup, logs, audio.
        assert!(!config_dir(&dest).join("remote.json").exists());
        assert!(!config_dir(&dest).join("tidal_session.json").exists());
        assert!(!config_dir(&dest).join("tidal-scheme.reg").exists());
        assert!(!dest.join("logs").exists());
        assert!(!cache_dir(&dest).join("1-lossless.fmp4").exists());
        // 1.x files are untouched, byte for byte.
        for (path, bytes) in before {
            assert_eq!(
                fs::read(&path).unwrap(),
                bytes,
                "{} changed",
                path.display()
            );
        }
        for path in all_files(&dest) {
            assert!(
                !path.to_string_lossy().ends_with(".tmp"),
                "left a temp file: {}",
                path.display()
            );
        }
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn an_existing_marker_is_never_rewritten() {
        let source = release_root("existing");
        let dest = temp_root("existing-dest");
        let original =
            b"{\"version\":1,\"imported_at\":\"2026-01-01T00:00:00Z\",\"from\":\"x\",\"files\":[]}";
        fs::write(dest.join(MARKER_FILE), original).unwrap();

        assert_eq!(import_if_needed(&source, &dest).unwrap(), None);

        assert_eq!(fs::read(dest.join(MARKER_FILE)).unwrap(), original);
        assert!(!config_dir(&dest).join("config.toml").exists());
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn a_missing_source_root_still_writes_empty_marker() {
        let dest = temp_root("missing-dest");
        let source = dest.join("no-such-release-root");

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        assert!(report.files.is_empty());
        assert!(report.skipped.is_empty());
        let marker = marker_of(&dest);
        assert_eq!(marker.version, 1);
        assert_eq!(marker.files, Vec::<String>::new());
        assert_eq!(marker.from, source.display().to_string());
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn a_partial_source_root_copies_what_exists() {
        let source = temp_root("partial");
        write(&config_dir(&source), "session.json", "{}");
        let dest = temp_root("partial-dest");

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        assert_eq!(
            report.files,
            vec![copied(&source, config_dir(&source), "session.json")]
        );
        assert!(config_dir(&dest).join("session.json").exists());
        assert!(!config_dir(&dest).join("config.toml").exists());
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    /// The retry after a failed run must not replace what the preview wrote in
    /// the meantime, even though the marker is still missing.
    #[test]
    fn a_failed_copy_retries_without_overwriting() {
        let source = release_root("failed");
        let dest = temp_root("failed-dest");
        // A file where the cache directory belongs makes the first cache copy
        // fail; the config files before it may already be complete.
        fs::create_dir_all(config_dir(&dest)).unwrap();
        fs::write(cache_dir(&dest), "not a directory").unwrap();

        let error = import_if_needed(&source, &dest).unwrap_err();
        assert!(error.contains("cache"), "{error}");
        assert!(!dest.join(MARKER_FILE).exists());

        // The preview ran and wrote its own state; then the blocker goes away.
        fs::write(config_dir(&dest).join("session.json"), "preview-session").unwrap();
        fs::remove_file(cache_dir(&dest)).unwrap();

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        assert_eq!(
            fs::read_to_string(config_dir(&dest).join("session.json")).unwrap(),
            "preview-session"
        );
        let marker = marker_of(&dest);
        assert_eq!(
            skipped_for(&marker, &copied(&dest, config_dir(&dest), "session.json")),
            Some(SKIP_PRESENT.to_string())
        );
        // The config files the failed run already copied are kept too.
        assert_eq!(
            skipped_for(&marker, &copied(&dest, config_dir(&dest), "config.toml")),
            Some(SKIP_PRESENT.to_string())
        );
        assert_eq!(
            report.files.len(),
            4,
            "only the four cache files were still missing: {:?}",
            report.files
        );
        assert!(all_files(&dest)
            .into_iter()
            .all(|path| !path.to_string_lossy().ends_with(".tmp")));
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    /// A marker deleted months into the preview's life must not turn the next
    /// start into a restore of the 1.x copies.
    #[test]
    fn existing_preview_data_survives_a_deleted_marker() {
        let source = release_root("deleted");
        let dest = temp_root("deleted-dest");
        write(&config_dir(&dest), "session.json", "preview-session");
        write(
            &config_dir(&dest),
            "config.toml",
            "[ui]\ndensity = \"spacious\"\n",
        );

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        assert_eq!(
            fs::read_to_string(config_dir(&dest).join("session.json")).unwrap(),
            "preview-session"
        );
        assert_eq!(
            fs::read_to_string(config_dir(&dest).join("config.toml")).unwrap(),
            "[ui]\ndensity = \"spacious\"\n"
        );
        let marker = marker_of(&dest);
        for name in ["session.json", "config.toml"] {
            assert_eq!(
                skipped_for(&marker, &copied(&dest, config_dir(&dest), name)),
                Some(SKIP_PRESENT.to_string()),
                "{name}"
            );
        }
        assert_eq!(
            report.files,
            vec![
                copied(&source, config_dir(&source), "session.parked.json"),
                copied(&source, config_dir(&source), "history.jsonl"),
                copied(&source, config_dir(&source), "device_caps.json"),
                copied(&source, cache_dir(&source), "track_flags.json"),
                copied(&source, cache_dir(&source), "palettes.json"),
                copied(&source, cache_dir(&source), "lyrics.json"),
                copied(&source, cache_dir(&source), "album_dates.json"),
            ]
        );
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn history_stops_at_the_last_complete_line() {
        let source = release_root("history");
        write(
            &config_dir(&source),
            "history.jsonl",
            "{\"track_id\":1}\n{\"track_id\":2}\n{\"track_id\":",
        );
        let dest = temp_root("history-dest");

        import_if_needed(&source, &dest).unwrap().unwrap();

        assert_eq!(
            fs::read_to_string(config_dir(&dest).join("history.jsonl")).unwrap(),
            "{\"track_id\":1}\n{\"track_id\":2}\n"
        );
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn history_without_a_complete_line_is_skipped() {
        let source = release_root("fragment");
        write(&config_dir(&source), "history.jsonl", "{\"track_id\":1");
        let dest = temp_root("fragment-dest");

        let report = import_if_needed(&source, &dest).unwrap().unwrap();

        assert!(!config_dir(&dest).join("history.jsonl").exists());
        assert_eq!(
            skipped_for(
                &marker_of(&dest),
                &copied(&dest, config_dir(&dest), "history.jsonl")
            ),
            Some(SKIP_NO_COMPLETE_LINE.to_string())
        );
        assert!(report
            .skipped
            .iter()
            .any(|skipped| skipped.reason == SKIP_NO_COMPLETE_LINE));
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn an_unparseable_config_is_skipped_so_the_preview_starts_from_defaults() {
        let source = temp_root("malformed");
        write(&config_dir(&source), "config.toml", "not = [valid");
        let dest = temp_root("malformed-dest");

        import_if_needed(&source, &dest).unwrap().unwrap();

        assert!(!config_dir(&dest).join("config.toml").exists());
        assert_eq!(
            skipped_for(
                &marker_of(&dest),
                &copied(&dest, config_dir(&dest), "config.toml")
            ),
            Some(SKIP_CONFIG_UNPARSEABLE.to_string())
        );
        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn rfc3339_formats_known_instants() {
        assert_eq!(rfc3339_utc(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339_utc(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)),
            "2023-11-14T22:13:20Z"
        );
        assert_eq!(
            rfc3339_utc(UNIX_EPOCH + std::time::Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
    }

    #[test]
    fn rfc3339_reads_back_what_it_writes() {
        for secs in [0_u64, 951_782_400, 1_700_000_000, 1_795_990_400] {
            let time = UNIX_EPOCH + std::time::Duration::from_secs(secs);
            assert_eq!(
                parse_rfc3339_utc(&rfc3339_utc(time)),
                Some(secs as i64),
                "{secs}"
            );
        }
        for bad in [
            "",
            "2026-11-29",
            "2026-11-29T22:13:20",
            "2026-11-29T22:13:20+01:00",
            "2026-13-01T00:00:00Z",
            "2026-02-30T00:00:00Z",
            "2026-11-29T24:00:00Z",
            "2026-11-29 22:13:20Z",
            "+026-11-29T22:13:20Z",
        ] {
            assert_eq!(parse_rfc3339_utc(bad), None, "{bad}");
        }
    }
}
