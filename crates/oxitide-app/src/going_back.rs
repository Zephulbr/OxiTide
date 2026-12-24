//! 1.2.1: going back from 2.0 (spec `2026-12-19-oxitide-backups-and-going-back-design.md`,
//! BK-D1 and BK-D2; plan `2026-12-19-v1.2.1-going-back.md`).
//!
//! OxiTide 2.0 converts the data in the shared data root one way, and leaves
//! `migration.json` there. 1.x running on that data would lose the queue, fail
//! to read the history, and drop 2.0's sources and folders at its first
//! settings save. So `main()` asks this module first, before it reads any
//! config or state file:
//!
//! 1. `going-back.json` (the journal) present: an earlier choice did not
//!    finish. It is finished now, without asking (`at_startup`).
//! 2. `migration.json` present: the gate app runs instead of 1.x. Its one
//!    window offers **Restore my data** (put back, with a complete
//!    `config.v1-backup-*`) or **Start fresh**, and **Quit**.
//!
//! Both choices first move 2.0's data into `v2-set-aside-<YYYY-MM-DD>` in the
//! data root, entry by entry, by rename: everything in the config folder and,
//! on Windows, everything else in the data root, except the logs, the audio
//! cache files, local cover thumbnails (`cache/art`), the 1.x backups, earlier
//! set-aside folders and this module's own files. The set-aside folder mirrors
//! the data root, so 2.0 can take it back (BK-D5). Put back then copies the
//! backup into the config folder, each file checked against its manifest. Last,
//! 2.0's version is stored as skipped in `updates.json` (plan P-4) and the
//! journal is removed.
//!
//! Nothing is ever deleted. Every step is a rename or a checked copy, recorded
//! in the journal first, so a crash at any point re-runs to the same result.
//!
//! The gate exists in 1.x only: a 2.x build that carries this file (a forward
//! merge) never runs it.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::Manager;

use crate::commands;

/// 2.0's first-run marker (`migrate.rs` on `release/2.x`).
const MARKER_FILE: &str = "migration.json";
/// The journal; every file this module writes in the data root starts with
/// `going-back.`.
const JOURNAL_FILE: &str = "going-back.json";
pub const JOURNAL_PREFIX: &str = "going-back.";
const JOURNAL_VERSION: u32 = 1;
/// 2.0's backups of the 1.x config folder: `config.v1-backup-<date>[-<n>]`.
const BACKUP_PREFIX: &str = "config.v1-backup-";
const MANIFEST_FILE: &str = "manifest.json";
const MANIFEST_VERSION: u32 = 1;
/// Where 2.0's data waits: `v2-set-aside-<date>[-<n>]`.
pub const SET_ASIDE_PREFIX: &str = "v2-set-aside-";
const PARTIAL_SUFFIX: &str = ".partial";
const COPY_SUFFIX: &str = ".going-back.tmp";

/// The user's choice in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    PutBack,
    StartFresh,
}

/// What `detect` found in the data root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    /// `migration.json`'s `at` (RFC 3339), when the marker read.
    pub converted_at: Option<String>,
    /// 2.0 found no 1.x data here and started with its own (`outcome: fresh`).
    pub fresh: bool,
    /// 2.0's version from the marker, stored as skipped after going back.
    pub skip_version: Option<String>,
    /// The newest 1.x backup that checks out against its manifest.
    pub backup: Option<Backup>,
    /// The choice of a run that did not finish (`going-back.json`).
    pub resume: Option<Choice>,
    /// Why finishing that run failed at this start.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    /// The folder's name in the data root.
    pub name: String,
    /// The manifest's `created_at` (RFC 3339).
    pub created_at: Option<String>,
}

/// `get_going_back`'s payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GoingBackDto {
    pub converted_at: Option<String>,
    pub fresh: bool,
    pub has_backup: bool,
    pub backup_at: Option<String>,
    pub resume: Option<Choice>,
    pub error: Option<String>,
}

impl Found {
    fn dto(&self) -> GoingBackDto {
        GoingBackDto {
            converted_at: self.converted_at.clone(),
            fresh: self.fresh,
            has_backup: self.backup.is_some(),
            backup_at: self.backup.as_ref().and_then(|b| b.created_at.clone()),
            resume: self.resume,
            error: self.error.clone(),
        }
    }
}

// ---- Detection --------------------------------------------------------------

/// The parts of `migration.json` this module reads; anything else is ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct MarkerView {
    outcome: Option<String>,
    at: Option<String>,
    app_version: Option<String>,
}

/// `None` without a marker; `Some(None)` for a marker that does not read.
fn read_marker(root: &Path) -> Option<Option<MarkerView>> {
    let path = root.join(MARKER_FILE);
    if !path.is_file() {
        return None;
    }
    match fs::read(&path) {
        Ok(bytes) => Some(serde_json::from_slice::<MarkerView>(&bytes).ok()),
        Err(e) => {
            tracing::warn!("could not read {}: {e}", path.display());
            Some(None)
        }
    }
}

/// What 2.0 left in `root`, the data root. Reads only the journal, the marker
/// and the 1.x backups; writes nothing. `None` means 1.x starts as usual.
pub fn detect(root: &Path) -> Option<Found> {
    let journal_error = match read_journal(root) {
        Ok(Some(journal)) => {
            return Some(Found {
                resume: Some(journal.choice),
                ..Found::default()
            })
        }
        Ok(None) => None,
        Err(e) => {
            tracing::warn!("{e}; asking again");
            Some(e)
        }
    };
    let marker = match read_marker(root) {
        Some(marker) => marker,
        // A journal that did not read means a run started: ask again.
        None if journal_error.is_some() => None,
        None => return None,
    };
    let mut found = Found {
        backup: newest_backup(root),
        ..Found::default()
    };
    match marker {
        Some(marker) => {
            found.converted_at = marker.at;
            found.skip_version = marker.app_version;
            found.fresh = marker.outcome.as_deref() == Some("fresh");
        }
        None => tracing::warn!("{MARKER_FILE} does not read; treating the data as converted"),
    }
    Some(found)
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: u32,
    #[serde(default)]
    created_at: Option<String>,
    files: Vec<ManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestEntry {
    path: String,
    size: u64,
    sha256: String,
}

/// `config.v1-backup-<YYYY-MM-DD>[-<n>]` → (date, n), `n` = 1 without a
/// suffix. The same rule as `migrate.rs`.
fn parse_backup_name(name: &str) -> Option<(String, u32)> {
    let rest = name.strip_prefix(BACKUP_PREFIX)?;
    let date = rest.get(..10)?;
    let shape_ok = date.char_indices().all(|(i, c)| match i {
        4 | 7 => c == '-',
        _ => c.is_ascii_digit(),
    });
    if !shape_ok {
        return None;
    }
    let n = match &rest[10..] {
        "" => 1,
        suffix => {
            let n: u32 = suffix.strip_prefix('-')?.parse().ok()?;
            if n < 2 || suffix != format!("-{n}") {
                return None;
            }
            n
        }
    };
    Some((date.to_string(), n))
}

/// The newest backup folder whose every file matches its manifest.
fn newest_backup(root: &Path) -> Option<Backup> {
    let mut found: Vec<((String, u32), String)> = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let key = parse_backup_name(&name)?;
            entry.path().is_dir().then_some((key, name))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .rev()
        .find_map(|(_, name)| match verify_backup(&root.join(&name)) {
            Ok(manifest) => Some(Backup {
                name,
                created_at: manifest.created_at,
            }),
            Err(e) => {
                tracing::warn!(backup = %name, "not used: {e}");
                None
            }
        })
}

/// Read a backup's manifest and check every file it lists (size and SHA-256).
fn verify_backup(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join(MANIFEST_FILE);
    let bytes = fs::read(&path).map_err(|e| named(&path, e))?;
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|_| format!("{MANIFEST_FILE} did not read"))?;
    if manifest.version != MANIFEST_VERSION {
        return Err(format!("{MANIFEST_FILE} version {}", manifest.version));
    }
    for entry in &manifest.files {
        if !safe_relative(&entry.path) {
            return Err(format!("{MANIFEST_FILE} names an unsafe path"));
        }
        let (size, sha256) = hash_file(&under(dir, &entry.path))?;
        if size != entry.size || sha256 != entry.sha256 {
            return Err(format!("{} does not match the manifest", entry.path));
        }
    }
    Ok(manifest)
}

// ---- The set-aside plan -----------------------------------------------------

/// `oxitide-audio`'s cache files: committed entries, their sidecars, downloads
/// in flight and the write probe (`migrate.rs` `is_audio_cache_file`).
fn is_audio_cache_file(name: &str) -> bool {
    name.ends_with(".fmp4")
        || name.ends_with(".fmp4.meta")
        || name.ends_with(".part")
        || name.starts_with(".oxitide-probe-")
}

/// Top-level entries of the data root or the config folder that are never
/// 2.0's data: the logs (this process writes them), 1.x backups, set-aside
/// folders and this module's files.
fn kept_at_top(name: &str, is_dir: bool) -> bool {
    (name == "logs" && is_dir)
        || name.starts_with(BACKUP_PREFIX)
        || name.starts_with(SET_ASIDE_PREFIX)
        || name.starts_with(JOURNAL_PREFIX)
}

/// The config folder's path inside the data root: `["config"]` on Windows,
/// empty on Linux.
fn config_prefix(root: &Path, config_dir: &Path) -> Result<Vec<String>, String> {
    let rel = config_dir
        .strip_prefix(root)
        .map_err(|_| "the config folder is not in the data root".to_string())?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.len() > 1 {
        return Err("the config folder is not directly in the data root".to_string());
    }
    Ok(parts)
}

/// Local covers' thumbnails, `cache/art` in the config folder.
fn is_thumbnails(rel: &[String], prefix: &[String]) -> bool {
    rel.len() == prefix.len() + 2
        && rel.starts_with(prefix)
        && rel[prefix.len()] == "cache"
        && rel[prefix.len() + 1] == "art"
}

/// What moves into the set-aside folder, as paths relative to the data root
/// with `/` (BK-D2). A folder moves whole unless it holds something that stays
/// (an audio cache file or `cache/art`); then its entries are planned one by
/// one. Links and other non-files stay where they are.
pub fn set_aside_plan(root: &Path, config_dir: &Path) -> Result<Vec<String>, String> {
    let prefix = config_prefix(root, config_dir)?;
    let mut plan = Vec::new();
    if let Some(config_name) = prefix.first() {
        plan_dir(root, &[], &prefix, Some(config_name), &mut plan)?;
    }
    if config_dir.is_dir() {
        plan_dir(root, &prefix, &prefix, None, &mut plan)?;
    }
    Ok(plan)
}

fn sorted_entries(dir: &Path) -> Result<Vec<(String, PathBuf, fs::Metadata)>, String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| named(dir, e))? {
        let entry = entry.map_err(|e| named(dir, e))?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: a name that is not UTF-8", path.display()))?;
        let meta = fs::symlink_metadata(&path).map_err(|e| named(&path, e))?;
        entries.push((name, path, meta));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

/// Plan the entries of the folder at `rel`. `skip` is the config folder's name
/// while walking a Windows data root (that folder is walked on its own).
fn plan_dir(
    root: &Path,
    rel: &[String],
    prefix: &[String],
    skip: Option<&String>,
    plan: &mut Vec<String>,
) -> Result<(), String> {
    let top = rel.is_empty() || rel == prefix;
    for (name, path, meta) in sorted_entries(&under_parts(root, rel))? {
        if top && (kept_at_top(&name, meta.is_dir()) || skip == Some(&name)) {
            continue;
        }
        let mut child = rel.to_vec();
        child.push(name.clone());
        if meta.is_dir() {
            if is_thumbnails(&child, prefix) {
                continue;
            }
            if holds_kept(&path, &child, prefix)? {
                plan_dir(root, &child, prefix, None, plan)?;
            } else {
                plan.push(child.join("/"));
            }
        } else if meta.is_file() && !is_audio_cache_file(&name) {
            plan.push(child.join("/"));
        }
    }
    Ok(())
}

/// Whether the folder at `rel` holds an audio cache file or `cache/art`.
fn holds_kept(dir: &Path, rel: &[String], prefix: &[String]) -> Result<bool, String> {
    for (name, path, meta) in sorted_entries(dir)? {
        let mut child = rel.to_vec();
        child.push(name.clone());
        if meta.is_dir() {
            if is_thumbnails(&child, prefix) || holds_kept(&path, &child, prefix)? {
                return Ok(true);
            }
        } else if meta.is_file() && is_audio_cache_file(&name) {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---- Apply ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    /// Entries are moving into `<set_aside>.partial`.
    SettingAside,
    /// The folder is complete and renamed; put back copies the backup next.
    SetAside,
}

/// `going-back.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Journal {
    version: u32,
    choice: Choice,
    /// The set-aside folder's name in the data root, without `.partial`.
    set_aside: String,
    /// The backup folder put back (put back only).
    #[serde(default)]
    backup: Option<String>,
    /// 2.0's version, stored as skipped at the end.
    #[serde(default)]
    skip_version: Option<String>,
    started_at: String,
    stage: Stage,
    /// Entries moved so far, relative to the data root.
    #[serde(default)]
    moved: Vec<String>,
    /// Backup files copied so far, relative to the config folder.
    #[serde(default)]
    copied: Vec<String>,
}

/// `Ok(None)` without a journal.
fn read_journal(root: &Path) -> Result<Option<Journal>, String> {
    let path = root.join(JOURNAL_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(named(&path, e)),
    };
    match serde_json::from_slice::<Journal>(&bytes) {
        Ok(journal) if journal.version == JOURNAL_VERSION && safe_name(&journal.set_aside) => {
            Ok(Some(journal))
        }
        _ => Err(format!("{JOURNAL_FILE} did not read")),
    }
}

/// The choice of a run that did not finish, for 2.0's first run, which finishes
/// it with [`apply`] before it takes the data back (BK-D5). A journal that does
/// not read is left where it is.
pub fn unfinished(root: &Path) -> Option<Choice> {
    match read_journal(root) {
        Ok(journal) => journal.map(|journal| journal.choice),
        Err(e) => {
            tracing::warn!("{e}; left as it is");
            None
        }
    }
}

fn write_journal(root: &Path, journal: &Journal) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(journal).map_err(|e| e.to_string())?;
    write_atomic(&root.join(JOURNAL_FILE), &bytes)
}

/// A point the tests stop at, as if the process ended right after it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    JournalWritten,
    Moved(String),
    SetAside,
    Copied(String),
    SkipStored,
}

type Hook<'a> = &'a dyn Fn(&Step) -> io::Result<()>;

fn no_hook(_: &Step) -> io::Result<()> {
    Ok(())
}

fn stop_at(hook: Hook<'_>, step: Step) -> Result<(), String> {
    hook(&step).map_err(|e| e.to_string())
}

/// Carry out `choice`, or finish the run the journal records (its choice
/// wins). Returns the set-aside folder. On an error the journal stays, and the
/// next call continues from where this one stopped.
pub fn apply(
    root: &Path,
    config_dir: &Path,
    choice: Choice,
    now: SystemTime,
) -> Result<PathBuf, String> {
    apply_with(root, config_dir, choice, now, &no_hook)
}

/// For `migrate.rs`'s tests: a run that stops, as if the process ended, after
/// `steps` steps.
#[cfg(test)]
pub(crate) fn apply_stopping_after(
    root: &Path,
    config_dir: &Path,
    choice: Choice,
    now: SystemTime,
    steps: usize,
) -> Result<PathBuf, String> {
    let passed = std::cell::Cell::new(0);
    apply_with(root, config_dir, choice, now, &|_| {
        if passed.get() == steps {
            return Err(io::Error::other("stopped"));
        }
        passed.set(passed.get() + 1);
        Ok(())
    })
}

fn apply_with(
    root: &Path,
    config_dir: &Path,
    choice: Choice,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<PathBuf, String> {
    let mut journal = match read_journal(root) {
        Ok(Some(journal)) => {
            if journal.choice != choice {
                tracing::info!(choice = ?journal.choice, "finishing the earlier choice");
            }
            journal
        }
        earlier => {
            if let Err(e) = earlier {
                tracing::warn!("{e}; starting over");
            }
            let journal = new_journal(root, choice, now)?;
            write_journal(root, &journal)?;
            stop_at(hook, Step::JournalWritten)?;
            journal
        }
    };
    let set_aside = root.join(&journal.set_aside);
    if journal.stage == Stage::SettingAside {
        let partial = root.join(format!("{}{PARTIAL_SUFFIX}", journal.set_aside));
        // Renamed already when the process ended before the journal said so.
        let renamed = !exists(&partial)? && exists(&set_aside)?;
        if !renamed {
            fs::create_dir_all(&partial).map_err(|e| named(&partial, e))?;
            for rel in set_aside_plan(root, config_dir)? {
                let from = under(root, &rel);
                let to = under(&partial, &rel);
                if exists(&to)? {
                    return Err(format!("{rel} is in the set-aside folder already"));
                }
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(|e| named(parent, e))?;
                }
                rename_retrying(&from, &to).map_err(|e| named(&from, e))?;
                journal.moved.push(rel.clone());
                write_journal(root, &journal)?;
                stop_at(hook, Step::Moved(rel))?;
            }
            rename_retrying(&partial, &set_aside).map_err(|e| named(&set_aside, e))?;
            sync_dir(root);
        }
        journal.stage = Stage::SetAside;
        write_journal(root, &journal)?;
        stop_at(hook, Step::SetAside)?;
    }
    if journal.choice == Choice::PutBack {
        let name = journal
            .backup
            .clone()
            .ok_or_else(|| format!("{JOURNAL_FILE} names no backup"))?;
        let dir = root.join(&name);
        let manifest = verify_backup(&dir).map_err(|e| format!("{name}: {e}"))?;
        for entry in &manifest.files {
            copy_checked(
                &under(&dir, &entry.path),
                &under(config_dir, &entry.path),
                entry,
            )?;
            if !journal.copied.contains(&entry.path) {
                journal.copied.push(entry.path.clone());
                write_journal(root, &journal)?;
            }
            stop_at(hook, Step::Copied(entry.path.clone()))?;
        }
    }
    store_skip(config_dir, &journal)?;
    stop_at(hook, Step::SkipStored)?;
    let path = root.join(JOURNAL_FILE);
    fs::remove_file(&path).map_err(|e| named(&path, e))?;
    tracing::info!(
        choice = ?journal.choice,
        set_aside = %set_aside.display(),
        moved = journal.moved.len(),
        copied = journal.copied.len(),
        "went back from 2.0"
    );
    Ok(set_aside)
}

/// A new run's journal. Put back refuses here, before anything changes, when
/// no backup checks out.
fn new_journal(root: &Path, choice: Choice, now: SystemTime) -> Result<Journal, String> {
    let backup = match choice {
        Choice::PutBack => Some(
            newest_backup(root)
                .ok_or_else(|| "no copy of the 1.x data matches its manifest".to_string())?
                .name,
        ),
        Choice::StartFresh => None,
    };
    let skip_version = read_marker(root).flatten().and_then(|m| m.app_version);
    Ok(Journal {
        version: JOURNAL_VERSION,
        choice,
        set_aside: free_set_aside_name(root, &utc_date(now))?,
        backup,
        skip_version,
        started_at: rfc3339_utc(now),
        stage: Stage::SettingAside,
        moved: Vec::new(),
        copied: Vec::new(),
    })
}

fn free_set_aside_name(root: &Path, date: &str) -> Result<String, String> {
    for n in 1..=999u32 {
        let name = if n == 1 {
            format!("{SET_ASIDE_PREFIX}{date}")
        } else {
            format!("{SET_ASIDE_PREFIX}{date}-{n}")
        };
        let partial = root.join(format!("{name}{PARTIAL_SUFFIX}"));
        if !exists(&root.join(&name))? && !exists(&partial)? {
            return Ok(name);
        }
    }
    Err("no free name for the set-aside folder".to_string())
}

/// Plan P-4: after going back, 1.x is quiet about the 2.0 version that
/// converted the data (Settings → Updates still offers it). Start fresh also
/// counts as a fresh install for What's new.
fn store_skip(config_dir: &Path, journal: &Journal) -> Result<(), String> {
    let Some(version) = journal.skip_version.clone() else {
        return Ok(());
    };
    let path = config_dir.join("updates.json");
    let mut state = crate::update_state::load(&path).unwrap_or_default();
    state.skipped = Some(version);
    if journal.choice == Choice::StartFresh && state.notes_seen.is_none() {
        state.notes_seen = Some(env!("CARGO_PKG_VERSION").to_string());
    }
    crate::update_state::save(&path, &state)
}

/// Copy one backup file into place through `<name>.going-back.tmp`, checking
/// what was written against the manifest before the rename.
fn copy_checked(source: &Path, target: &Path, entry: &ManifestEntry) -> Result<(), String> {
    let parent = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| named(parent, e))?;
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(COPY_SUFFIX);
    let tmp = target.with_file_name(name);
    let (size, sha256) = match copy_hashing(source, &tmp) {
        Ok(done) => done,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if size != entry.size || sha256 != entry.sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{} changed while it was copied", entry.path));
    }
    rename_retrying(&tmp, target).map_err(|e| named(target, e))?;
    sync_dir(parent);
    Ok(())
}

// ---- Startup and the gate app -----------------------------------------------

/// The data root and the config folder. A debug build can point both at a
/// scratch folder with `OXITIDE_GOING_BACK_ROOT` (smoke tier A); release
/// builds ignore it.
fn startup_roots() -> Option<(PathBuf, PathBuf)> {
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("OXITIDE_GOING_BACK_ROOT").map(PathBuf::from) {
        let config = if cfg!(windows) {
            root.join("config")
        } else {
            root.clone()
        };
        tracing::info!(root = %root.display(), "going back: scratch root");
        return Some((root, config));
    }
    let config = directories::ProjectDirs::from("", "", "OxiTide")?
        .config_dir()
        .to_path_buf();
    #[cfg(windows)]
    let root = config.parent()?.to_path_buf();
    #[cfg(not(windows))]
    let root = config.clone();
    Some((root, config))
}

/// The gate's state: the roots and what was found.
pub struct Gate {
    root: PathBuf,
    config_dir: PathBuf,
    found: Mutex<Found>,
    busy: AtomicBool,
}

impl Gate {
    pub fn dto(&self) -> GoingBackDto {
        self.found.lock().unwrap_or_else(|e| e.into_inner()).dto()
    }

    /// One run at a time; the page keeps its buttons busy as well.
    pub fn apply(&self, choice: Choice) -> Result<(), String> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("already running".to_string());
        }
        let result = apply(&self.root, &self.config_dir, choice, SystemTime::now());
        self.busy.store(false, Ordering::SeqCst);
        if let Err(e) = &result {
            tracing::warn!(?choice, "going back stopped: {e}");
        }
        result.map(|_| ())
    }
}

/// Called by `main()` right after logging starts, before anything reads a
/// config or state file. `None`: 1.x starts as usual. A run the journal
/// records is finished here; only a failure shows the gate.
pub fn at_startup() -> Option<Gate> {
    if env!("CARGO_PKG_VERSION_MAJOR") != "1" {
        return None;
    }
    let (root, config_dir) = startup_roots()?;
    let mut found = detect(&root)?;
    if let Some(choice) = found.resume {
        match apply(&root, &config_dir, choice, SystemTime::now()) {
            // Finished: 1.x starts as usual, unless 2.0 left more behind.
            Ok(_) => found = detect(&root)?,
            Err(e) => {
                tracing::warn!(?choice, "could not finish going back: {e}");
                found.error = Some(e);
            }
        }
    }
    tracing::info!(
        fresh = found.fresh,
        version = found.skip_version.as_deref().unwrap_or("unknown"),
        backup = found.backup.as_ref().map(|b| b.name.as_str()).unwrap_or("none"),
        resume = ?found.resume,
        "OxiTide 2.0 converted this data; asking before 1.x starts"
    );
    Some(Gate {
        root,
        config_dir,
        found: Mutex::new(found),
        busy: AtomicBool::new(false),
    })
}

/// The gate app (plan P-1, P-2): single-instance, one window on
/// `going-back.html`, only the going-back commands. No tray, hotkeys, phone
/// remote, media controls, player or updater; nothing reads the config.
/// Closing the window quits, like Quit.
pub fn run_gate(mut context: tauri::Context<tauri::Wry>, gate: Gate) {
    // The configured window is the full app's; the gate opens its own.
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .manage(gate)
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                let window = webview.window();
                let _ = window.show();
                let _ = window.set_focus();
            }
        })
        .setup(|app| {
            // "main", so the default capability (window controls) applies.
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("going-back.html".into()),
            )
            .title("OxiTide")
            .inner_size(560.0, 500.0)
            .min_inner_size(440.0, 400.0)
            .maximizable(false)
            .center()
            .visible(false)
            .build()?;
            // The page's first frame follows its saved theme; this only
            // avoids a white flash before it.
            let os_light = matches!(window.theme(), Ok(tauri::Theme::Light));
            let (r, g, b) = if !os_light {
                (0x17, 0x12, 0x0e)
            } else {
                (0xf6, 0xf1, 0xea)
            };
            let _ = window.set_background_color(Some(tauri::window::Color(r, g, b, 255)));
            // A page that never reports its load still shows.
            let handle = app.handle().clone();
            let _ = std::thread::Builder::new()
                .name("oxitide-gate-show".into())
                .spawn(move || {
                    std::thread::sleep(crate::window::FIRST_SHOW_FALLBACK);
                    if let Some(window) = handle.get_webview_window("main") {
                        let _ = window.show();
                    }
                });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_going_back,
            commands::going_back_apply,
            commands::going_back_quit,
        ])
        .run(context)
        .expect("error while running OxiTide");
}

// ---- Files ------------------------------------------------------------------

fn under(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

fn under_parts(base: &Path, rel: &[String]) -> PathBuf {
    rel.iter()
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// One path component of this module's own naming.
fn safe_name(name: &str) -> bool {
    safe_relative(name) && !name.contains('/')
}

fn named(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

fn exists(path: &Path) -> Result<bool, String> {
    path.try_exists().map_err(|e| named(path, e))
}

/// Copy `source` to a new `target`, synced; the size and SHA-256 of what was
/// read.
fn copy_hashing(source: &Path, target: &Path) -> Result<(u64, String), String> {
    let mut input = File::open(source).map_err(|e| named(source, e))?;
    let mut output = File::create(target).map_err(|e| named(target, e))?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = input.read(&mut buffer).map_err(|e| named(source, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output
            .write_all(&buffer[..read])
            .map_err(|e| named(target, e))?;
        size += read as u64;
    }
    output.sync_all().map_err(|e| named(target, e))?;
    Ok((size, hex(&hasher.finalize())))
}

fn hash_file(path: &Path) -> Result<(u64, String), String> {
    let mut input = File::open(path).map_err(|e| named(path, e))?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = input.read(&mut buffer).map_err(|e| named(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((size, hex(&hasher.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `<name>.tmp`, written and synced, then renamed over the file.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let written = File::create(&tmp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(named(&tmp, e));
    }
    rename_retrying(&tmp, path).map_err(|e| named(path, e))?;
    if let Some(parent) = path.parent() {
        sync_dir(parent);
    }
    Ok(())
}

/// A rename Windows can refuse for a moment (a virus scanner holding a file
/// open): a few tries, under a second in all (`migrate.rs`).
fn rename_retrying(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        const ACCESS_DENIED: i32 = 5;
        const SHARING_VIOLATION: i32 = 32;
        let mut delay = std::time::Duration::from_millis(50);
        for _ in 0..4 {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(e) if matches!(e.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION)) => {
                    std::thread::sleep(delay);
                    delay *= 2;
                }
                Err(e) => return Err(e),
            }
        }
    }
    fs::rename(from, to)
}

/// Make a rename durable (Unix); NTFS journals its metadata itself.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Err(e) = File::open(dir).and_then(|dir| dir.sync_all()) {
        tracing::debug!("could not sync {}: {e}", dir.display());
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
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

fn unix_secs(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn utc_date(now: SystemTime) -> String {
    let (year, month, day) = civil_from_days(unix_secs(now).div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

fn rfc3339_utc(now: SystemTime) -> String {
    let secs = unix_secs(now);
    let rest = secs.rem_euclid(86_400);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        utc_date(now),
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU32;
    use std::time::Duration;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// 2026-12-19T10:00:00Z.
    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_797_674_400)
    }

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-going-back-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(base: &Path, rel: &str, text: &str) {
        let path = under(base, rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn sha(text: &str) -> String {
        hex(&Sha256::digest(text.as_bytes()))
    }

    /// A 1.x backup as 2.0 writes it, mirroring a config folder.
    fn backup(root: &Path, name: &str, files: &[(&str, &str)]) {
        let dir = root.join(name);
        let entries: Vec<_> = files
            .iter()
            .map(|(rel, text)| {
                put(&dir, rel, text);
                serde_json::json!({ "path": rel, "size": text.len(), "sha256": sha(text) })
            })
            .collect();
        let manifest = serde_json::json!({
            "version": 1,
            "created_at": "2026-12-02T09:30:00Z",
            "app_version": "2.0.0",
            "from": "C:\\Users\\x\\AppData\\Roaming\\OxiTide\\config",
            "files": entries,
            "excluded": 3
        });
        fs::write(dir.join(MANIFEST_FILE), manifest.to_string()).unwrap();
    }

    const V1_FILES: &[(&str, &str)] = &[
        ("config.toml", "[ui]\ntheme = \"dark\"\n"),
        ("session.json", "{\"queue\":[{\"track_id\":1}]}"),
        ("history.jsonl", "{\"track_id\":1}\n"),
        ("updates.json", "{\"notes_seen\":\"1.2.0\"}"),
        ("cache/track_flags.json", "{\"v1\":true}"),
    ];

    /// A root after 2.0's first run. `windows` puts the config folder in
    /// `root/config` with 2.0's root files beside it; otherwise the config
    /// folder is the root (Linux).
    fn converted_root(tag: &str, windows: bool) -> (PathBuf, PathBuf) {
        let root = temp_root(tag);
        let config = if windows {
            root.join("config")
        } else {
            root.clone()
        };
        for (rel, text) in [
            (
                "config.toml",
                "[sources]\n[local]\nroots = [\"D:/Music\"]\n",
            ),
            ("session.json", "{\"queue\":[{\"track_id\":\"tidal:1\"}]}"),
            ("history.jsonl", "{\"track_id\":\"tidal:1\"}\n"),
            ("library.db", "playlists"),
            ("updates.json", "{\"notes_seen\":\"2.0.0\"}"),
            ("cache/track_flags.json", "{\"v2\":true}"),
            ("cache/lyrics.json", "{}"),
            ("cache/a.fmp4", "audio"),
            ("cache/a.fmp4.meta", "meta"),
            ("cache/b.fmp4.part", "partial audio"),
            ("cache/.oxitide-probe-1", ""),
            ("cache/art/1.jpg", "thumb"),
        ] {
            put(&config, rel, text);
        }
        put(&root, "logs/oxitide.log", "log");
        put(
            &root,
            MARKER_FILE,
            r#"{"version":1,"outcome":"migrated","at":"2026-12-02T09:31:00Z","app_version":"2.0.0","files":[]}"#,
        );
        put(&root, "migration.lock", "");
        put(&root, "backups/daily-2026-12-18/library.db", "playlists");
        put(&root, "local.db", "index");
        backup(&root, "config.v1-backup-2026-12-02", V1_FILES);
        (root, config)
    }

    /// Every file under `root`, by its path with `/`.
    fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    files.insert(rel, fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    fn text(root: &Path, rel: &str) -> String {
        fs::read_to_string(under(root, rel)).unwrap()
    }

    #[test]
    fn nothing_to_do_without_a_marker() {
        let root = temp_root("none");
        put(&root, "config/config.toml", "[ui]\n");
        assert_eq!(detect(&root), None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_converted_root_offers_the_newest_good_backup() {
        let (root, _) = converted_root("detect", true);
        backup(&root, "config.v1-backup-2026-12-02-2", V1_FILES);
        // The newest backup does not match its manifest: the older one is used.
        put(
            &root,
            "config.v1-backup-2026-12-02-2/config.toml",
            "changed",
        );
        let found = detect(&root).unwrap();
        assert_eq!(found.converted_at.as_deref(), Some("2026-12-02T09:31:00Z"));
        assert_eq!(found.skip_version.as_deref(), Some("2.0.0"));
        assert!(!found.fresh);
        assert_eq!(found.resume, None);
        let backup = found.backup.unwrap();
        assert_eq!(backup.name, "config.v1-backup-2026-12-02");
        assert_eq!(backup.created_at.as_deref(), Some("2026-12-02T09:30:00Z"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fresh_and_unreadable_markers_still_ask() {
        let root = temp_root("fresh");
        put(
            &root,
            MARKER_FILE,
            r#"{"version":1,"outcome":"fresh","at":"2026-12-02T09:31:00Z","app_version":"2.0.0"}"#,
        );
        let found = detect(&root).unwrap();
        assert!(found.fresh);
        assert_eq!(found.backup, None, "start fresh");

        put(&root, MARKER_FILE, "{ not json");
        let found = detect(&root).unwrap();
        assert_eq!(found.converted_at, None, "no date");
        assert_eq!(found.skip_version, None);
        assert!(!found.fresh);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn detection_changes_nothing() {
        let (root, _) = converted_root("read-only", true);
        let before = snapshot(&root);
        let mtimes = |root: &Path| -> BTreeMap<String, SystemTime> {
            snapshot(root)
                .keys()
                .map(|rel| {
                    (
                        rel.clone(),
                        fs::metadata(under(root, rel)).unwrap().modified().unwrap(),
                    )
                })
                .collect()
        };
        let times = mtimes(&root);
        assert!(detect(&root).is_some());
        assert_eq!(snapshot(&root), before);
        assert_eq!(mtimes(&root), times);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_plan_sets_aside_2_0_data_on_windows() {
        let (root, config) = converted_root("plan-win", true);
        let plan = set_aside_plan(&root, &config).unwrap();
        assert_eq!(
            plan,
            [
                "backups",
                "local.db",
                "migration.json",
                "migration.lock",
                "config/cache/lyrics.json",
                "config/cache/track_flags.json",
                "config/config.toml",
                "config/history.jsonl",
                "config/library.db",
                "config/session.json",
                "config/updates.json",
            ]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_plan_sets_aside_2_0_data_on_linux() {
        let (root, config) = converted_root("plan-linux", false);
        let plan = set_aside_plan(&root, &config).unwrap();
        assert_eq!(
            plan,
            [
                "backups",
                "cache/lyrics.json",
                "cache/track_flags.json",
                "config.toml",
                "history.jsonl",
                "library.db",
                "local.db",
                "migration.json",
                "migration.lock",
                "session.json",
                "updates.json",
            ]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn audio_cache_files_never_move_wherever_they_are() {
        let root = temp_root("plan-cache");
        let config = root.join("config");
        put(&config, "mycache/x.fmp4", "audio");
        put(&config, "mycache/notes.json", "{}");
        put(&config, "other/a.json", "{}");
        put(&root, "art-store/a.jpg", "picture");
        let plan = set_aside_plan(&root, &config).unwrap();
        assert_eq!(
            plan,
            ["art-store", "config/mycache/notes.json", "config/other"]
        );
        let _ = fs::remove_dir_all(root);
    }

    fn assert_put_back(root: &Path, config: &Path, windows: bool) {
        let aside = root.join("v2-set-aside-2026-12-19");
        let c = if windows { "config/" } else { "" };
        for (rel, v1) in V1_FILES.iter().filter(|(rel, _)| *rel != "updates.json") {
            assert_eq!(&text(config, rel), v1, "{rel} is 1.x's again");
        }
        let updates: serde_json::Value =
            serde_json::from_str(&text(config, "updates.json")).unwrap();
        assert_eq!(updates["skipped"], "2.0.0", "P-4");
        assert_eq!(updates["notes_seen"], "1.2.0", "the backup's own");
        assert_eq!(
            text(&aside, &format!("{c}config.toml")),
            "[sources]\n[local]\nroots = [\"D:/Music\"]\n"
        );
        assert_eq!(
            text(&aside, &format!("{c}cache/track_flags.json")),
            "{\"v2\":true}"
        );
        assert_eq!(text(&aside, &format!("{c}library.db")), "playlists");
        assert!(text(&aside, "migration.json").contains("migrated"));
        assert_eq!(text(&aside, "local.db"), "index");
        assert_eq!(
            text(&aside, "backups/daily-2026-12-18/library.db"),
            "playlists"
        );
        for kept in [
            "cache/a.fmp4",
            "cache/a.fmp4.meta",
            "cache/b.fmp4.part",
            "cache/.oxitide-probe-1",
            "cache/art/1.jpg",
        ] {
            assert!(under(config, kept).is_file(), "{kept} stays");
        }
        assert!(!config.join("library.db").exists());
        assert!(!config.join("cache/lyrics.json").exists());
        assert!(!root.join(MARKER_FILE).exists());
        assert!(!root.join(JOURNAL_FILE).exists());
        assert_eq!(text(root, "logs/oxitide.log"), "log");
        assert!(
            root.join("config.v1-backup-2026-12-02")
                .join(MANIFEST_FILE)
                .is_file(),
            "the backup stays"
        );
        assert_eq!(detect(root), None, "1.x starts as usual");
    }

    #[test]
    fn put_back_on_windows() {
        let (root, config) = converted_root("put-back-win", true);
        let aside = apply(&root, &config, Choice::PutBack, now()).unwrap();
        assert_eq!(aside, root.join("v2-set-aside-2026-12-19"));
        assert_put_back(&root, &config, true);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn put_back_on_linux() {
        let (root, config) = converted_root("put-back-linux", false);
        apply(&root, &config, Choice::PutBack, now()).unwrap();
        assert_put_back(&root, &config, false);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn start_fresh_leaves_only_what_stays() {
        let (root, config) = converted_root("fresh-win", true);
        apply(&root, &config, Choice::StartFresh, now()).unwrap();
        let left: Vec<String> = snapshot(&config).into_keys().collect();
        assert_eq!(
            left,
            [
                "cache/.oxitide-probe-1",
                "cache/a.fmp4",
                "cache/a.fmp4.meta",
                "cache/art/1.jpg",
                "cache/b.fmp4.part",
                "updates.json",
            ]
        );
        let updates: serde_json::Value =
            serde_json::from_str(&text(&config, "updates.json")).unwrap();
        assert_eq!(updates["skipped"], "2.0.0");
        assert_eq!(
            updates["notes_seen"],
            env!("CARGO_PKG_VERSION"),
            "no What's new"
        );
        assert!(root
            .join("v2-set-aside-2026-12-19/config/config.toml")
            .is_file());
        assert_eq!(detect(&root), None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn nothing_is_ever_deleted() {
        for choice in [Choice::PutBack, Choice::StartFresh] {
            let (root, config) = converted_root("kept", true);
            let before = snapshot(&root);
            apply(&root, &config, choice, now()).unwrap();
            let after = snapshot(&root);
            for (rel, bytes) in &before {
                let aside = format!("v2-set-aside-2026-12-19/{rel}");
                assert!(
                    after.get(rel) == Some(bytes) || after.get(&aside) == Some(bytes),
                    "{choice:?}: {rel} is gone"
                );
            }
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn a_backup_that_does_not_match_changes_nothing() {
        let (root, config) = converted_root("mismatch", true);
        put(&root, "config.v1-backup-2026-12-02/history.jsonl", "edited");
        let before = snapshot(&root);
        assert!(detect(&root).unwrap().backup.is_none(), "start fresh only");
        let error = apply(&root, &config, Choice::PutBack, now()).unwrap_err();
        assert!(error.contains("manifest"), "{error}");
        assert_eq!(snapshot(&root), before);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let (root, config) = converted_root("taken", true);
        fs::create_dir(root.join("v2-set-aside-2026-12-19")).unwrap();
        let aside = apply(&root, &config, Choice::StartFresh, now()).unwrap();
        assert_eq!(aside, root.join("v2-set-aside-2026-12-19-2"));
        let _ = fs::remove_dir_all(root);
    }

    /// Every step of a run, then a crash right after each one: the next run
    /// finishes with exactly the files of a run that never stopped.
    #[test]
    fn every_crash_point_re_runs_to_the_same_result() {
        for windows in [true, false] {
            for choice in [Choice::PutBack, Choice::StartFresh] {
                let (root, config) = converted_root("reference", windows);
                let steps = Cell::new(0usize);
                apply_with(&root, &config, choice, now(), &|_| {
                    steps.set(steps.get() + 1);
                    Ok(())
                })
                .unwrap();
                let expected = snapshot(&root);
                let _ = fs::remove_dir_all(&root);
                assert!(steps.get() > 10, "{} steps", steps.get());

                for stop in 0..steps.get() {
                    let (root, config) = converted_root("crash", windows);
                    let seen = Cell::new(0usize);
                    let crash = |_: &Step| {
                        let n = seen.get();
                        seen.set(n + 1);
                        if n == stop {
                            Err(io::Error::other("crash"))
                        } else {
                            Ok(())
                        }
                    };
                    assert!(apply_with(&root, &config, choice, now(), &crash).is_err());
                    assert!(root.join(JOURNAL_FILE).is_file(), "the journal stays");
                    let found = detect(&root).unwrap();
                    assert_eq!(found.resume, Some(choice));
                    // The next start finishes the same choice, whatever is asked.
                    let other = match choice {
                        Choice::PutBack => Choice::StartFresh,
                        Choice::StartFresh => Choice::PutBack,
                    };
                    apply(&root, &config, other, now()).unwrap();
                    assert_eq!(
                        snapshot(&root),
                        expected,
                        "windows {windows}, {choice:?}, stopped after step {stop}"
                    );
                    let _ = fs::remove_dir_all(root);
                }
            }
        }
    }

    #[test]
    fn a_journal_that_does_not_read_asks_again() {
        let (root, config) = converted_root("bad-journal", true);
        put(&root, JOURNAL_FILE, "{ broken");
        let found = detect(&root).unwrap();
        assert_eq!(found.resume, None);
        assert!(found.backup.is_some());
        apply(&root, &config, Choice::PutBack, now()).unwrap();
        assert_put_back(&root, &config, true);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dates_are_utc() {
        assert_eq!(rfc3339_utc(now()), "2026-12-19T10:00:00Z");
        assert_eq!(utc_date(UNIX_EPOCH), "1970-01-01");
    }

    /// Plan P-1: the gate is decided before `main()` reads any config or state
    /// file, and it runs instead of the full app.
    #[test]
    fn main_asks_before_it_reads_anything() {
        // 2.x carries this file but never runs the gate; `migrate.rs` checks
        // that its `main()` does not call it.
        if env!("CARGO_PKG_VERSION_MAJOR") != "1" {
            return;
        }
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main()").expect("fn main")..];
        let at = |needle: &str| {
            body.find(needle)
                .unwrap_or_else(|| panic!("`{needle}` in main()"))
        };
        let gate = at("going_back::at_startup()");
        assert!(at("init_logging();") < gate, "logging first");
        for read in [
            "config::config_path()",
            "Config::load_reporting()",
            "select_token_store",
            "TrackFlagsStore::start",
            "session::session_path()",
            "history::history_path()",
            "tauri::Builder::default()",
        ] {
            assert!(gate < at(read), "the gate comes before `{read}`");
        }
        let gate_block = &body[gate..gate + body[gate..].find('}').unwrap()];
        assert!(gate_block.contains("going_back::run_gate(context, gate);"));
        assert!(gate_block.contains("return;"));
    }
}
