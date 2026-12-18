//! Self-update (Track 12; update flow spec `2026-12-18-oxitide-update-flow-design.md`):
//! checks the GitHub release manifest, downloads a newer build in the
//! background and installs it through `tauri-plugin-updater` when the listener
//! says so. The webview never talks to the plugin; it calls the thin commands
//! in `commands.rs`, which land here.
//!
//! The manifest carries the parsed release notes of the newest releases
//! (`changelog`, written by `scripts/release/make-manifest.mjs`); a check hands
//! the UI the entries between the installed version and the offered one.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::Notify;

use crate::state::AppState;
use crate::update_state::{self, compare_versions, ResumeMarker};

/// Delay before the background check so it never competes with startup.
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(10);

/// Debug builds only: a different manifest URL for testing (spec §5, tier B).
/// The plugin accepts `http://` endpoints in debug builds.
const ENDPOINT_OVERRIDE_VAR: &str = "OXITIDE_UPDATE_ENDPOINT";

/// Debug builds only: the version a check acts as if installed (tier B).
const INSTALLED_OVERRIDE_VAR: &str = "OXITIDE_UPDATE_AS_VERSION";

/// What the UI needs to decide whether to offer updates at all.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateSupport {
    pub supported: bool,
    /// Why updates are unavailable (shown instead of the buttons).
    pub reason: Option<String>,
    pub current_version: String,
    pub check_on_start: bool,
}

/// One kind of change in a release's notes, in the order the app shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    New,
    Improvements,
    Fixes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseItem {
    /// Inline Markdown (bold, code, links), rendered by the UI without HTML.
    pub text: String,
    /// GitHub issue numbers, shown as chips.
    #[serde(default)]
    pub issues: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseSection {
    pub kind: SectionKind,
    pub items: Vec<ReleaseItem>,
}

/// One release's notes, as `scripts/release/notes.mjs` writes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseEntry {
    pub version: String,
    pub summary: String,
    /// "Before you update" paragraphs (a one-way migration, say).
    #[serde(default)]
    pub before: Vec<String>,
    #[serde(default)]
    pub sections: Vec<ReleaseSection>,
}

/// A newer release found by a check.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    /// The manifest's plain-text notes (what builds before 1.2 showed).
    pub notes: Option<String>,
    /// RFC 3339 publication time from the manifest, when present.
    pub date: Option<String>,
    /// Notes of every release after the installed one, up to this one,
    /// newest first. Empty for a manifest without `changelog`.
    pub changelog: Vec<ReleaseEntry>,
    /// The user chose "Skip this version" for exactly this version.
    pub skipped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Where the found update stands, for a page reload to pick up the badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Available,
    Downloading,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateStatus {
    pub update: Option<UpdateInfo>,
    pub phase: Option<Phase>,
    pub progress: Option<UpdateProgress>,
}

/// The found update and its download (UF-D10). The bytes stay in memory until
/// they are installed or the app exits; nothing is written before that.
#[derive(Default)]
pub struct PendingUpdate {
    found: Option<(tauri_plugin_updater::Update, UpdateInfo)>,
    download: Download,
}

#[derive(Default)]
enum Download {
    #[default]
    Idle,
    Running {
        cancel: Arc<Notify>,
        progress: Option<UpdateProgress>,
    },
    Ready {
        version: String,
        bytes: Vec<u8>,
    },
}

impl PendingUpdate {
    fn phase(&self) -> Option<Phase> {
        self.found.as_ref()?;
        Some(match self.download {
            Download::Idle => Phase::Available,
            Download::Running { .. } => Phase::Downloading,
            Download::Ready { .. } => Phase::Ready,
        })
    }

    fn status(&self) -> UpdateStatus {
        UpdateStatus {
            update: self.found.as_ref().map(|(_, info)| info.clone()),
            phase: self.phase(),
            progress: match &self.download {
                Download::Running { progress, .. } => *progress,
                _ => None,
            },
        }
    }

    /// A check's result. A different version than the one held drops its
    /// download (a running one is cancelled).
    fn set_found(&mut self, found: Option<(tauri_plugin_updater::Update, UpdateInfo)>) {
        let same = matches!(
            (&self.found, &found),
            (Some((_, old)), Some((_, new))) if old.version == new.version
        );
        if !same {
            if let Download::Running { cancel, .. } = &self.download {
                cancel.notify_one();
            }
            self.download = Download::Idle;
        }
        self.found = found;
    }
}

/// Windows installers always update; on Linux only an AppImage can replace
/// itself (deb/AUR installs belong to the package manager).
fn support_reason(windows: bool, linux: bool, appimage: bool) -> Option<&'static str> {
    if windows || (linux && appimage) {
        None
    } else if linux {
        Some("Updates are managed by your package manager for this install.")
    } else {
        Some("Updates are not available on this platform.")
    }
}

pub fn support(check_on_start: bool) -> UpdateSupport {
    let reason = crate::identity::UPDATES_DISABLED_REASON.or_else(|| {
        support_reason(
            cfg!(windows),
            cfg!(target_os = "linux"),
            std::env::var_os("APPIMAGE").is_some(),
        )
    });
    UpdateSupport {
        supported: reason.is_none(),
        reason: reason.map(str::to_string),
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        check_on_start,
    }
}

fn ensure_supported(state: &AppState) -> Result<(), String> {
    match support(state.config().updates.check_on_start).reason {
        None => Ok(()),
        Some(reason) => Err(format!("unsupported: {reason}")),
    }
}

/// The plugin reports a missing manifest (`releases/latest` 404s while every
/// release is still a draft) as "Could not fetch a valid release JSON".
fn check_error(e: tauri_plugin_updater::Error) -> String {
    match e {
        tauri_plugin_updater::Error::ReleaseNotFound => {
            "update: no published release was found to check against".to_string()
        }
        e => format!("update: {e}"),
    }
}

/// The debug-only manifest override, when set to a URL.
fn endpoint_override() -> Option<tauri::Url> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let value = std::env::var(ENDPOINT_OVERRIDE_VAR).ok()?;
    match value.parse() {
        Ok(url) => Some(url),
        Err(e) => {
            tracing::warn!(
                "{ENDPOINT_OVERRIDE_VAR} is not a URL ({e}); using the release endpoint"
            );
            None
        }
    }
}

/// Debug builds only: check (and pick the notes) as if this older version
/// were installed, so a local manifest built from the real notes offers
/// something to a dev build (spec §5, tier B).
fn installed_override() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let value = std::env::var(INSTALLED_OVERRIDE_VAR).ok()?;
    if compare_versions(&value, &value).is_none() {
        tracing::warn!("{INSTALLED_OVERRIDE_VAR} is not a version: {value}");
        return None;
    }
    Some(value)
}

fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let mut builder = app.updater_builder();
    if let Some(url) = endpoint_override() {
        tracing::warn!("update check uses the test endpoint {url}");
        builder = builder
            .endpoints(vec![url])
            .map_err(|e| format!("update: {e}"))?;
    }
    if let Some(installed) = installed_override() {
        tracing::warn!("update check acts as if {installed} were installed");
        builder = builder.version_comparator(move |_, release| {
            compare_versions(&release.version.to_string(), &installed) == Some(Ordering::Greater)
        });
    }
    builder.build().map_err(|e| format!("update: {e}"))
}

/// The manifest's entries newer than `installed`, up to `offered`, newest
/// first. Entries that do not parse, or carry no version, are skipped.
pub fn changelog_between(
    raw: &serde_json::Value,
    installed: &str,
    offered: &str,
) -> Vec<ReleaseEntry> {
    let Some(list) = raw.get("changelog").and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    let mut entries: Vec<ReleaseEntry> = list
        .iter()
        .filter_map(|value| serde_json::from_value::<ReleaseEntry>(value.clone()).ok())
        .filter(|entry| {
            compare_versions(&entry.version, installed) == Some(Ordering::Greater)
                && matches!(
                    compare_versions(&entry.version, offered),
                    Some(Ordering::Less | Ordering::Equal)
                )
        })
        .collect();
    entries.sort_by(|a, b| compare_versions(&b.version, &a.version).unwrap_or(Ordering::Equal));
    entries
}

fn info_for(update: &tauri_plugin_updater::Update, skipped: Option<&str>) -> UpdateInfo {
    let installed = installed_override().unwrap_or_else(|| update.current_version.clone());
    UpdateInfo {
        version: update.version.clone(),
        changelog: changelog_between(&update.raw_json, &installed, &update.version),
        current_version: installed,
        notes: update.body.clone().filter(|body| !body.trim().is_empty()),
        date: update.date.map(|date| date.to_string()),
        skipped: skipped == Some(update.version.as_str()),
    }
}

/// Look for a newer release and remember it for the download. `Ok(None)`
/// means this build is current.
pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let state = app.state::<AppState>();
    ensure_supported(&state)?;
    let found = updater(app)?.check().await.map_err(check_error)?;
    let skipped = update_state::skipped();
    let found = found.map(|update| {
        let info = info_for(&update, skipped.as_deref());
        (update, info)
    });
    let info = found.as_ref().map(|(_, info)| info.clone());
    state.update.lock().unwrap().set_found(found);
    Ok(info)
}

pub fn status(state: &AppState) -> UpdateStatus {
    state.update.lock().unwrap().status()
}

/// Download the found update while the music plays. Resolves when the bytes
/// are ready; fails with `cancelled` when `cancel_download` stops it.
pub async fn download(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    ensure_supported(&state)?;
    let cancel = Arc::new(Notify::new());
    let update = {
        let mut pending = state.update.lock().unwrap();
        let update = pending
            .found
            .as_ref()
            .map(|(update, _)| update.clone())
            .ok_or_else(|| "no update is pending; check for updates first".to_string())?;
        match &pending.download {
            Download::Running { .. } => return Err("update: already downloading".into()),
            Download::Ready { version, .. } if *version == update.version => return Ok(()),
            _ => {}
        }
        pending.download = Download::Running {
            cancel: cancel.clone(),
            progress: None,
        };
        update
    };
    let version = update.version.clone();
    let progress_app = app.clone();
    let mut downloaded = 0u64;
    let result = tokio::select! {
        result = update.download(
            move |chunk, total| {
                downloaded += chunk as u64;
                let progress = UpdateProgress { downloaded, total };
                if let Download::Running { progress: slot, .. } =
                    &mut progress_app.state::<AppState>().update.lock().unwrap().download
                {
                    *slot = Some(progress);
                }
                let _ = progress_app.emit("update_progress", progress);
            },
            || {},
        ) => result.map_err(|e| format!("update: {e}")),
        _ = cancel.notified() => Err("cancelled".to_string()),
    };
    let mut pending = state.update.lock().unwrap();
    // A newer check may have replaced the update meanwhile; only the download
    // this call started is settled here.
    let ours =
        matches!(&pending.download, Download::Running { cancel: c, .. } if Arc::ptr_eq(c, &cancel));
    match result {
        Ok(bytes) if ours => {
            pending.download = Download::Ready { version, bytes };
            Ok(())
        }
        Ok(_) => Err("cancelled".to_string()),
        Err(e) => {
            if ours {
                pending.download = Download::Idle;
            }
            Err(e)
        }
    }
}

/// Stop a running download; nothing happens otherwise.
pub fn cancel_download(state: &AppState) {
    if let Download::Running { cancel, .. } = &state.update.lock().unwrap().download {
        cancel.notify_one();
    }
}

/// "Skip this version": no toast or badge for it at the next starts.
pub fn skip(state: &AppState, version: &str) -> Result<(), String> {
    update_state::update(|s| s.skipped = Some(version.to_string()))?;
    let mut pending = state.update.lock().unwrap();
    if let Some((_, info)) = pending.found.as_mut() {
        info.skipped = info.version == version;
    }
    Ok(())
}

/// Install the downloaded update and hand over to the new build. `resume`
/// says whether the relaunched build continues playback (UF-D12). Windows'
/// installer ends this process itself, so the same shutdown work as a normal
/// exit runs first; Linux restarts through the usual exit.
pub async fn install(app: &AppHandle, resume: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    ensure_supported(&state)?;
    let (update, bytes) = {
        let mut pending = state.update.lock().unwrap();
        let update = pending
            .found
            .as_ref()
            .map(|(update, _)| update.clone())
            .ok_or_else(|| "no update is pending; check for updates first".to_string())?;
        match std::mem::take(&mut pending.download) {
            Download::Ready { version, bytes } if version == update.version => (update, bytes),
            other => {
                pending.download = other;
                return Err("update: download the update first".to_string());
            }
        }
    };
    let marker_path = update_state::resume_path();
    if let Some(path) = &marker_path {
        let marker = ResumeMarker {
            from: update.current_version.clone(),
            to: update.version.clone(),
            resume,
            written_at: update_state::now_secs(),
        };
        if let Err(e) = update_state::write_resume(path, &marker) {
            tracing::warn!("could not write the resume file: {e}");
        }
    }
    #[cfg(windows)]
    crate::run_exit_work(app);
    if let Err(e) = update.install(&bytes) {
        // Nothing changed: keep the bytes for another try, drop the marker.
        if let Some(path) = &marker_path {
            let _ = std::fs::remove_file(path);
        }
        state.update.lock().unwrap().download = Download::Ready {
            version: update.version.clone(),
            bytes,
        };
        return Err(format!("update: {e}"));
    }
    #[cfg(not(windows))]
    app.restart();
    #[allow(unreachable_code)]
    Ok(())
}

/// Whether this start follows an install that asked to continue playback.
/// Reads and deletes the resume file, so only the first caller gets `true`.
pub fn take_resume() -> bool {
    let Some(marker) =
        update_state::resume_path().and_then(|path| update_state::take_resume(&path))
    else {
        return false;
    };
    let applies =
        update_state::resume_applies(&marker, env!("CARGO_PKG_VERSION"), update_state::now_secs());
    tracing::info!(from = %marker.from, to = %marker.to, applies, "update resume file");
    applies
}

/// Background check shortly after launch. Silent on failure; a found update is
/// announced with `update_available` (unless skipped) and never downloaded
/// unasked. Debug builds check only with the test endpoint set.
pub fn spawn_startup_check(app: &AppHandle) {
    if cfg!(debug_assertions) && endpoint_override().is_none() {
        return;
    }
    let state = app.state::<AppState>();
    let config = state.config();
    if !config.updates.check_on_start || support(true).reason.is_some() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_CHECK_DELAY).await;
        match check(&app).await {
            Ok(Some(info)) if info.skipped => {
                tracing::info!(version = %info.version, "update available (skipped)");
            }
            Ok(Some(info)) => {
                tracing::info!(version = %info.version, "update available");
                let _ = app.emit("update_available", info);
            }
            Ok(None) => tracing::info!("no update available"),
            Err(e) => tracing::info!("startup update check failed: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_missing_manifest_reads_as_no_published_release() {
        assert_eq!(
            check_error(tauri_plugin_updater::Error::ReleaseNotFound),
            "update: no published release was found to check against"
        );
    }

    #[test]
    fn windows_always_supports_updates() {
        assert_eq!(support_reason(true, false, false), None);
    }

    #[test]
    fn linux_needs_an_appimage() {
        assert_eq!(support_reason(false, true, true), None);
        assert!(support_reason(false, true, false)
            .unwrap()
            .contains("package manager"));
    }

    #[test]
    fn other_platforms_are_unsupported() {
        assert!(support_reason(false, false, false).is_some());
    }

    #[test]
    fn support_reports_the_crate_version_and_setting() {
        let report = support(false);
        assert_eq!(report.current_version, env!("CARGO_PKG_VERSION"));
        assert!(!report.check_on_start);
        assert_eq!(report.supported, report.reason.is_none());
    }

    #[test]
    fn the_identity_switch_decides_whether_updates_are_offered() {
        let report = support(false);
        match crate::identity::UPDATES_DISABLED_REASON {
            Some(reason) => {
                assert!(!report.supported);
                assert_eq!(report.reason.as_deref(), Some(reason));
            }
            None => assert_eq!(report.supported, report.reason.is_none()),
        }
    }

    fn entry(version: &str) -> serde_json::Value {
        json!({
            "version": version,
            "summary": format!("OxiTide {version}."),
            "before": [],
            "sections": [{ "kind": "fixes", "items": [{ "text": "**A fix.** Done.", "issues": [54] }] }]
        })
    }

    #[test]
    fn the_changelog_spans_the_installed_to_the_offered_version() {
        let raw = json!({
            "version": "1.2.2",
            "changelog": [entry("1.2.2"), entry("1.2.1"), entry("1.2.0"), entry("1.1.16")]
        });
        let versions = |installed, offered| {
            changelog_between(&raw, installed, offered)
                .into_iter()
                .map(|e| e.version)
                .collect::<Vec<_>>()
        };
        assert_eq!(versions("1.2.0", "1.2.2"), ["1.2.2", "1.2.1"]);
        assert_eq!(
            versions("1.1.9", "1.2.2"),
            ["1.2.2", "1.2.1", "1.2.0", "1.1.16"]
        );
        assert_eq!(versions("1.2.1", "1.2.1"), Vec::<String>::new());
        assert_eq!(
            versions("1.2.0", "1.2.1"),
            ["1.2.1"],
            "never past the offered version"
        );
        let first = &changelog_between(&raw, "1.2.1", "1.2.2")[0];
        assert_eq!(first.sections[0].kind, SectionKind::Fixes);
        assert_eq!(first.sections[0].items[0].issues, [54]);
    }

    #[test]
    fn a_changelog_is_sorted_and_tolerates_bad_entries() {
        let raw = json!({
            "changelog": [
                entry("1.2.0"),
                { "version": "1.2.5", "summary": "s", "sections": [{ "kind": "mystery", "items": [] }] },
                { "summary": "no version" },
                entry("not-a-version"),
                entry("1.2.2"),
                entry("2.0.0-1"),
            ]
        });
        let versions: Vec<_> = changelog_between(&raw, "1.1.16", "2.0.0")
            .into_iter()
            .map(|e| e.version)
            .collect();
        assert_eq!(versions, ["2.0.0-1", "1.2.2", "1.2.0"]);
    }

    #[test]
    fn a_manifest_without_a_changelog_has_none() {
        assert!(changelog_between(&json!({ "version": "1.2.0" }), "1.1.0", "1.2.0").is_empty());
        assert!(changelog_between(&json!({ "changelog": "x" }), "1.1.0", "1.2.0").is_empty());
    }

    #[test]
    fn an_entry_serializes_as_the_ui_reads_it() {
        let entry: ReleaseEntry = serde_json::from_value(entry("1.2.0")).unwrap();
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value["sections"][0]["kind"], "fixes");
        assert_eq!(value["sections"][0]["items"][0]["issues"][0], 54);
        assert_eq!(
            serde_json::to_value(Phase::Downloading).unwrap(),
            "downloading"
        );
    }

    #[test]
    fn nothing_found_has_no_phase() {
        let pending = PendingUpdate::default();
        let status = pending.status();
        assert_eq!(status.update, None);
        assert_eq!(status.phase, None);
        assert_eq!(status.progress, None);
    }
}
