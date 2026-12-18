//! Update bookkeeping next to the config (spec `2026-12-18-oxitide-update-flow-design.md`,
//! UF-D12–D14):
//!
//! - `updates.json`: a version the user chose to skip, and the last version whose
//!   release notes were shown (What's new after an update).
//! - `update_resume.json`: written just before an install, so the relaunched
//!   build can continue playback. It is read once at the next start and deleted.
//!
//! Both files are tiny and rewritten whole. A missing file reads as "none"; an
//! unreadable one is logged and reads as empty, like the other state files.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How long after an install the relaunched build still resumes playback.
pub const RESUME_WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// "Skip this version": no toast or badge for exactly this version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// The last version whose notes were shown after updating.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes_seen: Option<String>,
}

/// Written before an install; `resume` says whether playback should continue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeMarker {
    pub from: String,
    pub to: String,
    pub resume: bool,
    /// Unix seconds.
    pub written_at: u64,
}

/// How What's new shows on this start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WhatsNewMode {
    None,
    /// A toast with a What's new action (updates within a major).
    Toast,
    /// The What's new sheet opens by itself, once (a new major).
    Sheet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WhatsNew {
    pub mode: WhatsNewMode,
    /// Notes newer than this version are shown; `None` shows only `current`
    /// (an update from a build that kept no record).
    pub since: Option<String>,
    pub current: String,
}

pub fn updates_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("updates.json"))
}

pub fn resume_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("update_resume.json"))
}

/// `None` when the file does not exist; an unreadable file reads as empty.
pub fn load(path: &Path) -> Option<UpdateState> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("could not read {}: {e}", path.display());
            return Some(UpdateState::default());
        }
    };
    Some(serde_json::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!("ignoring an unreadable {}: {e}", path.display());
        UpdateState::default()
    }))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn save(path: &Path, state: &UpdateState) -> Result<(), String> {
    write_json(path, state)
}

/// Read, change and write `updates.json`; a no-op without a config directory.
pub fn update(change: impl FnOnce(&mut UpdateState)) -> Result<(), String> {
    let Some(path) = updates_path() else {
        return Ok(());
    };
    let mut state = load(&path).unwrap_or_default();
    change(&mut state);
    save(&path, &state)
}

/// The version the user skipped, if any.
pub fn skipped() -> Option<String> {
    updates_path()
        .and_then(|path| load(&path))
        .and_then(|state| state.skipped)
}

pub fn write_resume(path: &Path, marker: &ResumeMarker) -> Result<(), String> {
    write_json(path, marker)
}

/// Read and delete the resume file (used or not, it is never read twice).
pub fn take_resume(path: &Path) -> Option<ResumeMarker> {
    let text = std::fs::read_to_string(path).ok()?;
    let _ = std::fs::remove_file(path);
    serde_json::from_str(&text).ok()
}

/// Whether a resume file written before an install continues playback in the
/// build that is running now.
pub fn resume_applies(marker: &ResumeMarker, running: &str, now: u64) -> bool {
    marker.resume
        && marker.to == running
        && now >= marker.written_at
        && now - marker.written_at <= RESUME_WINDOW.as_secs()
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// What's new for this start. `state` is `updates.json` (`None` when absent);
/// `had_config` says whether a config existed before this start, which tells
/// a fresh install from an update from a build older than 1.2 (those kept no
/// `updates.json`, and were all 1.x).
pub fn whats_new(state: Option<&UpdateState>, had_config: bool, running: &str) -> WhatsNew {
    let decide = |mode, since| WhatsNew {
        mode,
        since,
        current: running.to_string(),
    };
    let seen = state.and_then(|s| s.notes_seen.as_deref());
    match seen {
        Some(seen) => match compare_versions(running, seen) {
            Some(Ordering::Greater) => {
                let mode = if major(running) > major(seen) {
                    WhatsNewMode::Sheet
                } else {
                    WhatsNewMode::Toast
                };
                decide(mode, Some(seen.to_string()))
            }
            // Already seen, a downgrade, or a version we cannot read.
            _ => decide(WhatsNewMode::None, None),
        },
        None if state.is_none() && !had_config => decide(WhatsNewMode::None, None),
        None => {
            let mode = if major(running) > Some(1) {
                WhatsNewMode::Sheet
            } else {
                WhatsNewMode::Toast
            };
            decide(mode, None)
        }
    }
}

/// Decide What's new at startup, before anything writes the config. A fresh
/// install records the running version, so its first update shows notes.
pub fn startup(had_config: bool, running: &str) -> WhatsNew {
    let Some(path) = updates_path() else {
        return whats_new(None, false, running);
    };
    let state = load(&path);
    let decision = whats_new(state.as_ref(), had_config, running);
    if state.is_none() && !had_config {
        let fresh = UpdateState {
            notes_seen: Some(running.to_string()),
            ..Default::default()
        };
        if let Err(e) = save(&path, &fresh) {
            tracing::warn!("could not write {}: {e}", path.display());
        }
    }
    decision
}

/// `(major, minor, patch, prerelease)` of `X.Y.Z` or `X.Y.Z-pre`.
fn parse_version(text: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (text, None),
    };
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??, pre);
    parts.next().is_none().then_some(version)
}

fn major(text: &str) -> Option<u64> {
    parse_version(text).map(|v| v.0)
}

/// Release versions in order; a prerelease sorts before its release. `None`
/// when either side is not a version.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (x, y) = (parse_version(a)?, parse_version(b)?);
    let core = (x.0, x.1, x.2).cmp(&(y.0, y.1, y.2));
    if core != Ordering::Equal {
        return Some(core);
    }
    Some(match (x.3, y.3) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(p), Some(q)) => match (p.parse::<u64>(), q.parse::<u64>()) {
            (Ok(p), Ok(q)) => p.cmp(&q),
            _ => p.cmp(q),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-update-state-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn seen(version: &str) -> UpdateState {
        UpdateState {
            notes_seen: Some(version.into()),
            ..Default::default()
        }
    }

    #[test]
    fn versions_compare_numerically() {
        use Ordering::*;
        assert_eq!(compare_versions("1.10.0", "1.9.9"), Some(Greater));
        assert_eq!(compare_versions("1.1.16", "1.1.9"), Some(Greater));
        assert_eq!(compare_versions("1.2.0", "1.2.0"), Some(Equal));
        assert_eq!(compare_versions("2.0.0-1", "2.0.0"), Some(Less));
        assert_eq!(compare_versions("2.0.0-2", "2.0.0-10"), Some(Less));
        assert_eq!(compare_versions("2.0.0-0", "1.9.9"), Some(Greater));
        assert_eq!(compare_versions("1.2", "1.2.0"), None);
        assert_eq!(compare_versions("1.2.0-", "1.2.0"), None);
        assert_eq!(compare_versions("v1.2.0", "1.2.0"), None);
    }

    #[test]
    fn state_round_trips_and_reads_missing_or_corrupt_files() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("updates.json");
        assert_eq!(load(&path), None, "missing");
        let state = UpdateState {
            skipped: Some("1.2.1".into()),
            notes_seen: Some("1.2.0".into()),
        };
        save(&path, &state).unwrap();
        assert_eq!(load(&path), Some(state));
        assert!(!dir.join("updates.json.tmp").exists());
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(
            load(&path),
            Some(UpdateState::default()),
            "corrupt reads as empty"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_resume_file_is_read_once() {
        let dir = temp_dir("resume");
        let path = dir.join("update_resume.json");
        let marker = ResumeMarker {
            from: "1.2.0".into(),
            to: "1.2.1".into(),
            resume: true,
            written_at: 1000,
        };
        write_resume(&path, &marker).unwrap();
        assert_eq!(take_resume(&path), Some(marker));
        assert_eq!(take_resume(&path), None);
        assert!(!path.exists());
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(take_resume(&path), None);
        assert!(!path.exists(), "a corrupt file is removed too");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn playback_resumes_only_in_the_new_build_soon_after() {
        let marker = ResumeMarker {
            from: "1.2.0".into(),
            to: "1.2.1".into(),
            resume: true,
            written_at: 1000,
        };
        assert!(resume_applies(&marker, "1.2.1", 1005));
        assert!(resume_applies(&marker, "1.2.1", 1000 + 600));
        assert!(!resume_applies(&marker, "1.2.1", 1000 + 601), "too late");
        assert!(!resume_applies(&marker, "1.2.1", 999), "clock went back");
        assert!(
            !resume_applies(&marker, "1.2.0", 1005),
            "the install did not happen"
        );
        let paused = ResumeMarker {
            resume: false,
            ..marker
        };
        assert!(!resume_applies(&paused, "1.2.1", 1005));
    }

    #[test]
    fn whats_new_after_an_update() {
        let toast = whats_new(Some(&seen("1.2.0")), true, "1.2.1");
        assert_eq!(toast.mode, WhatsNewMode::Toast);
        assert_eq!(toast.since.as_deref(), Some("1.2.0"));
        assert_eq!(toast.current, "1.2.1");

        let sheet = whats_new(Some(&seen("1.2.3")), true, "2.0.0");
        assert_eq!(sheet.mode, WhatsNewMode::Sheet);
        assert_eq!(sheet.since.as_deref(), Some("1.2.3"));

        for running in ["1.2.0", "1.1.16"] {
            let none = whats_new(Some(&seen("1.2.0")), true, running);
            assert_eq!(none.mode, WhatsNewMode::None, "{running}: seen or older");
        }
    }

    #[test]
    fn whats_new_without_a_record() {
        // Fresh install: nothing to show.
        assert_eq!(whats_new(None, false, "1.2.0").mode, WhatsNewMode::None);
        // An update from 1.1.x (no updates.json yet): just this version.
        let from_old = whats_new(None, true, "1.2.0");
        assert_eq!(from_old.mode, WhatsNewMode::Toast);
        assert_eq!(from_old.since, None);
        // 1.1.x straight to 2.0: a new major.
        assert_eq!(whats_new(None, true, "2.0.0").mode, WhatsNewMode::Sheet);
        // A file without notes_seen (corrupt, or only a skip): as from 1.1.x.
        let skipped_only = UpdateState {
            skipped: Some("1.2.1".into()),
            ..Default::default()
        };
        assert_eq!(
            whats_new(Some(&skipped_only), false, "1.2.0").mode,
            WhatsNewMode::Toast
        );
    }
}
