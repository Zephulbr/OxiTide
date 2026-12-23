//! Adoption: another folder's 2.0 data becomes the release root's, with what 1.x
//! wrote since. The folder is a [`Donor`], one of two kinds:
//!
//! - **The preview** (plan `2026-11-29-v2-m7-migration.md`, T60; M7-D2 to M7-D6).
//! - **2.0's own data that 1.x set aside** (spec
//!   `2026-12-19-oxitide-backups-and-going-back-design.md`, BK-D5), when someone
//!   went back to 1.x and is on 2.0 again.
//!
//! The 1.x side is read **from the backup** (T59's, checked again before each
//! read), the other side from the donor's folder, which is **only read**: never
//! written, renamed or locked for writing. The preview build may be running, so
//! its databases are copied through SQLite (`VACUUM INTO`, then `quick_check` on
//! the copy), never as raw files. Nothing else opens a set-aside database, so its
//! files are copied and the copy is opened, which applies a `-wal` 2.0 left.
//!
//! What a set-aside folder does differently: its settings are 2.0's as they are
//! (nothing was reset), the phones and the update bookkeeping come back too, and
//! a queue 1.x never saved does not count as newer (see [`Stager::session`]).
//!
//! Three phases, so no failure leaves a half-adopted root:
//!
//! 1. **Stage.** Every file the root will hold is built in
//!    `migration.adopt.partial/files/` in the data root, mirroring the root, and
//!    `plan.json` lists them. Nothing in the root changes. A failure removes the
//!    folder (the run's own copies).
//! 2. **Commit.** The folder is renamed `migration.adopt`: from here a crash
//!    resumes the plan instead of staging again, so the result does not depend
//!    on what the donor holds by then.
//! 3. **Apply.** Each staged entry is renamed into its place. A file the backup
//!    holds byte for byte is replaced (as T59 replaces it); anything else there
//!    (a database, or a file the app wrote after a failed run) is moved aside as
//!    `<name>.replaced-<stamp>` and kept. A failure (or a panic, through
//!    [`recover_after_panic`]) undoes every step, last first, back to the files
//!    as they were; a crash leaves the journal, and the next start finishes it
//!    before anything reads the root. `migration.json` is written last, and the
//!    journal (only empty folders and the plan by then) is removed after it.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use oxitide_audio::output::OutputMode;
use oxitide_core::TrackRef;
use oxitide_local::db::rusqlite::{self, Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    complete_backups, copy_file, exists, hash_file, hex, named, new_marker, note_backup,
    parse_dated_name, read_optional, rename_retrying, sync_dir, try_lock, under, unix_millis,
    write_atomic, write_marker, write_new_synced, Hook, Manifest, MigrationError, MigrationReport,
    Outcome, Step, KEPT, MANIFEST_FILE, MARKER_FILE, PARTIAL_SUFFIX,
};
use crate::config::{Config, HotkeysConfig};
use crate::history::HistoryRecord;
use crate::import::{config_dir, parse_rfc3339_utc, relative, rfc3339_utc, SkippedFile};

/// The journal: staged files and the plan, in the data root.
pub(super) const JOURNAL_DIR: &str = "migration.adopt";
const PLAN_FILE: &str = "plan.json";
const PLAN_VERSION: u32 = 1;
/// The staged files inside the journal, at their paths in the root.
const STAGED_DIR: &str = "files";
/// The library's backup sets, in the data root (`config::backups_dir`).
const BACKUPS_DIR: &str = "backups";
/// `library.db`, in the config folder (`config::library_path`).
const LIBRARY_FILE: &str = "library.db";
/// 2.0's own small files in the config folder, brought over as they are: the
/// known Connect devices (`cast/mod.rs`) and the real formats of played TIDAL
/// tracks (`tidal_formats.rs`).
const V2_FILES: &[&str] = &["cast_devices.json", "tidal_formats.jsonl"];
/// Files both 1.x and 2.0 write. From the preview they stay 1.x's (M7-D5: its
/// phones are paired with another port). From a set-aside folder they are the
/// ones 2.0 had here: the paired phones, and what What's new already showed.
const SET_ASIDE_FILES: &[&str] = &["remote.json", "updates.json"];
/// SQLite's companions of a database file.
const DB_SIDECARS: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// Reasons in `skipped`: fixed text that never quotes a file.
const UNREADABLE: &str = "did not read";
const NOT_UTF8: &str = "not UTF-8";
const DAMAGED: &str = "did not pass its check";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DonorKind {
    Preview,
    SetAside,
}

/// A folder of 2.0 data to adopt, laid out like a data root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Donor {
    kind: DonorKind,
    root: PathBuf,
    /// The marker's `since` (RFC 3339 UTC): the preview's `imported_at` as
    /// written, or when 2.0 last wrote the set-aside data.
    since: String,
    /// 1.x's plays that started at or after this (Unix seconds) are added.
    since_secs: i64,
}

impl Donor {
    /// The preview root at `root`: `Ok(None)` when it has no `import.json` (it is
    /// then not one to adopt: left alone, and the 1.x data is migrated in
    /// place). An `import.json` that cannot be read, or whose `imported_at` does
    /// not read, stops the run (the next start tries again): migrating in place
    /// and writing `migration.json` would leave the preview's data behind for
    /// good.
    ///
    /// `imported_at` is the point after which 1.x's writes are newer.
    pub(super) fn preview(root: &Path) -> Result<Option<Self>, String> {
        let path = root.join(crate::import::MARKER_FILE);
        let Some(bytes) = read_optional(&path)? else {
            return Ok(None);
        };
        let marker = serde_json::from_slice::<crate::import::ImportMarker>(&bytes)
            .map_err(|_| "the preview's import.json did not read".to_string())?;
        let since_secs = parse_rfc3339_utc(&marker.imported_at)
            .ok_or_else(|| "the preview's import time did not read".to_string())?;
        Ok(Some(Self {
            kind: DonorKind::Preview,
            root: root.to_path_buf(),
            since: marker.imported_at,
            since_secs,
        }))
    }

    /// The newest `v2-set-aside-*` folder in the data root that holds 2.0 data
    /// (BK-D5). Newest by when its data was converted, from its own
    /// `migration.json`: the folder's name has only a date, and a number that is
    /// free again once an older folder was deleted.
    ///
    /// That time is also the point after which 1.x's plays are newer. 1.x did not
    /// run between the conversion and going back, and the plays from before the
    /// conversion are 2.0's already, or were cleared there on purpose. Without a
    /// marker that reads, the day in the name stands in for it.
    pub(super) fn newest_set_aside(root: &Path) -> Result<Option<Self>, String> {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(named(root, e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| named(root, e))?;
            let name = entry.file_name();
            let Some((date, n)) = name
                .to_str()
                .and_then(|name| parse_dated_name(name, crate::going_back::SET_ASIDE_PREFIX))
            else {
                continue;
            };
            let path = entry.path();
            if !path.is_dir() || !holds_v2_data(&path) {
                continue;
            }
            let day = format!("{date}T00:00:00Z");
            let day_secs = parse_rfc3339_utc(&day).unwrap_or(0);
            let since_secs = converted_at(&path).unwrap_or(day_secs);
            let since = last_written(&path).map(rfc3339_utc).unwrap_or(day);
            found.push((
                (since_secs, date, n),
                Self {
                    kind: DonorKind::SetAside,
                    root: path,
                    since,
                    since_secs,
                },
            ));
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(found.pop().map(|(_, donor)| donor))
    }

    /// For the log and the errors.
    fn what(&self) -> &'static str {
        match self.kind {
            DonorKind::Preview => "the preview",
            DonorKind::SetAside => "the 2.0 data 1.x set aside",
        }
    }
}

/// The files that make a folder worth taking back.
const V2_STATE: &[&str] = &["config.toml", "session.json", "history.jsonl", LIBRARY_FILE];

fn holds_v2_data(root: &Path) -> bool {
    let config = config_dir(root);
    V2_STATE.iter().any(|name| config.join(name).is_file())
        || root
            .join(oxitide_local::index::DATABASE_FILE_NAME)
            .is_file()
}

/// `migration.json`'s `at` in a set-aside folder, in Unix seconds. Read loosely:
/// a later 2.x may have written an outcome this build does not know.
fn converted_at(root: &Path) -> Option<i64> {
    let bytes = fs::read(root.join(MARKER_FILE)).ok()?;
    let marker = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    parse_rfc3339_utc(marker.get("at")?.as_str()?)
}

/// When 2.0 last wrote its data (the moves into the folder keep the times).
fn last_written(root: &Path) -> Option<SystemTime> {
    let config = config_dir(root);
    V2_STATE
        .iter()
        .filter_map(|name| fs::metadata(config.join(name)).ok()?.modified().ok())
        .max()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntryKind {
    File,
    /// A SQLite file: placed with no companions, and whatever was there (with
    /// its `-wal` and `-shm`) is always moved aside, never replaced.
    Database,
    /// A library backup set, placed whole, only where nothing is.
    Folder,
}

/// One staged file or folder. Paths are relative to the data root, with `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PlanEntry {
    target: String,
    kind: EntryKind,
    /// The staged file's SHA-256 (not for a folder).
    #[serde(default)]
    sha256: Option<String>,
    /// The backup's copy of the file at `target`: its path in the backup and
    /// its SHA-256. A target that still holds exactly that is replaced.
    #[serde(default)]
    replaces: Option<Replaced>,
    /// Where anything else found at `target` is moved (and kept).
    aside: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Replaced {
    path: String,
    sha256: String,
}

/// `plan.json`: what the apply phase does, and the marker it writes after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Plan {
    version: u32,
    created_at: String,
    backup_dir: Option<String>,
    marker: super::Marker,
    entries: Vec<PlanEntry>,
}

/// Whether a committed journal waits to be applied (a crash during the apply).
pub(super) fn committed(root: &Path) -> Result<bool, String> {
    exists(&root.join(JOURNAL_DIR))
}

fn partial_dir(root: &Path) -> PathBuf {
    root.join(format!("{JOURNAL_DIR}{PARTIAL_SUFFIX}"))
}

/// A staging that never committed (the process stopped): the run's own,
/// incomplete copies. The caller holds the lock.
pub(super) fn remove_stale_partial(root: &Path) -> Result<(), String> {
    let partial = partial_dir(root);
    if exists(&partial)? {
        fs::remove_dir_all(&partial).map_err(|e| named(&partial, e))?;
    }
    Ok(())
}

/// A journal left by a run that finished (the process stopped between the
/// marker and the clean-up). It is removed only while it holds nothing but the
/// plan and empty folders, which is all a finished run leaves.
pub(super) fn remove_leftover_journal(root: &Path) {
    let journal = root.join(JOURNAL_DIR);
    let partial = partial_dir(root);
    if !journal.exists() && !partial.exists() {
        return;
    }
    let Ok(Some(_lock)) = try_lock(root) else {
        return;
    };
    if let Err(e) = remove_stale_partial(root) {
        tracing::warn!("could not remove the unfinished staging: {e}");
    }
    if !journal.exists() {
        return;
    }
    match holds_files(&journal.join(STAGED_DIR)) {
        Ok(false) => {
            if let Err(e) = fs::remove_dir_all(&journal) {
                tracing::warn!("could not remove {}: {e}", journal.display());
            }
        }
        Ok(true) => tracing::warn!(
            journal = %journal.display(),
            "a finished run left staged files; they are kept"
        ),
        Err(e) => tracing::warn!("could not read the journal: {e}"),
    }
}

/// Whether anything but a folder is under `dir` (absent counts as empty).
fn holds_files(dir: &Path) -> Result<bool, String> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let entries = match fs::read_dir(&next) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(named(&next, e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| named(&next, e))?;
            let kind = entry.file_type().map_err(|e| named(&entry.path(), e))?;
            if kind.is_dir() {
                stack.push(entry.path());
            } else {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Stage, commit and apply. `backup` is the 1.x side (`None` when the root
/// held no 1.x file). The caller holds the lock and removed any stale staging.
pub(super) fn adopt(
    root: &Path,
    backup: Option<(&Path, &Manifest)>,
    donor: &Donor,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<MigrationReport, String> {
    let partial = partial_dir(root);
    fs::create_dir_all(&partial).map_err(|e| named(&partial, e))?;
    let plan = match stage(root, backup, donor, &partial, now, hook) {
        Ok(plan) => plan,
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            return Err(e);
        }
    };
    let journal = root.join(JOURNAL_DIR);
    if let Err(e) = rename_retrying(&partial, &journal) {
        let _ = fs::remove_dir_all(&partial);
        return Err(named(&journal, e));
    }
    sync_dir(root);
    tracing::info!(
        files = plan.entries.len(),
        from = donor.what(),
        "the data to adopt is staged; applying it"
    );
    finish(root, plan, now, hook)
}

fn read_plan(root: &Path) -> Result<Plan, String> {
    let path = root.join(JOURNAL_DIR).join(PLAN_FILE);
    let bytes = fs::read(&path).map_err(|e| named(&path, e))?;
    let plan =
        serde_json::from_slice::<Plan>(&bytes).map_err(|_| format!("{PLAN_FILE} did not read"))?;
    if plan.version != PLAN_VERSION {
        return Err(format!("{PLAN_FILE} version {}", plan.version));
    }
    Ok(plan)
}

/// Finish a committed journal after a crash: the same plan, the same result.
/// The donor's folder is not read again.
pub(super) fn resume(
    root: &Path,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<MigrationReport, MigrationError> {
    let plan = read_plan(root).map_err(|message| MigrationError {
        message,
        backup_dir: None,
    })?;
    let backup_dir = plan.backup_dir.as_ref().map(PathBuf::from);
    note_backup(backup_dir.as_deref());
    tracing::info!("finishing the adoption a stopped run committed");
    finish(root, plan, now, hook).map_err(|message| MigrationError {
        message,
        backup_dir,
    })
}

/// After a panic in a run (caught at startup, so the app goes on in this
/// process): a committed adoption is undone, so the app never runs on a
/// half-adopted root, and the next start tries again. A run that got as far as
/// `migration.json` is left as it is.
pub(super) fn recover_after_panic(root: &Path) {
    let Ok(Some(_lock)) = try_lock(root) else {
        return;
    };
    if root.join(MARKER_FILE).exists() {
        return;
    }
    if let Err(e) = remove_stale_partial(root) {
        tracing::warn!("could not remove the unfinished staging: {e}");
    }
    if !root.join(JOURNAL_DIR).exists() {
        return;
    }
    match read_plan(root) {
        Ok(plan) => {
            if roll_back(root, &plan) {
                remove_journal(root);
                tracing::info!("the interrupted adoption was undone");
            } else {
                tracing::error!(
                    "the interrupted adoption could not be fully undone; the next start finishes it"
                );
            }
        }
        Err(e) => tracing::error!("the adoption's plan did not read: {e}"),
    }
}

/// Apply the plan, then the marker. Any failure undoes the applied steps.
fn finish(
    root: &Path,
    plan: Plan,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<MigrationReport, String> {
    let marker_path = root.join(MARKER_FILE);
    let mut marker = plan.marker.clone();
    marker.at = rfc3339_utc(now);
    let done = hook(&Step::Committed)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            for entry in &plan.entries {
                apply_one(root, entry, hook)?;
            }
            Ok(())
        })
        .and_then(|()| hook(&Step::BeforeMarker).map_err(|e| e.to_string()))
        .and_then(|()| write_marker(root, &marker_path, &marker, hook));
    if let Err(error) = done {
        return Err(if roll_back(root, &plan) {
            remove_journal(root);
            format!("the adoption failed and was undone: {error}")
        } else {
            format!(
                "the adoption failed and could not be fully undone; the next start finishes it: {error}"
            )
        });
    }
    remove_journal(root);
    Ok(MigrationReport {
        marker_path,
        marker,
    })
}

fn remove_journal(root: &Path) {
    let journal = root.join(JOURNAL_DIR);
    if let Err(e) = fs::remove_dir_all(&journal) {
        tracing::warn!("could not remove {}: {e}", journal.display());
    }
}

// ---- Staging -----------------------------------------------------------------

/// One side of a merged file.
enum Side<T> {
    Absent,
    /// Present but its reader refused it (the reason is fixed text).
    Unreadable(String),
    /// Read, with the file's modification time (Unix ms) when known.
    Read(T, Option<u64>),
}

impl<T> Side<T> {
    fn value(self) -> Option<T> {
        match self {
            Side::Read(value, _) => Some(value),
            _ => None,
        }
    }

    fn reason(&self) -> Option<String> {
        match self {
            Side::Unreadable(reason) => Some(reason.clone()),
            _ => None,
        }
    }

    fn mtime(&self) -> u64 {
        match self {
            Side::Read(_, mtime) => mtime.unwrap_or(0),
            _ => 0,
        }
    }
}

type Parse<'p, T> = &'p dyn Fn(&str) -> Result<T, String>;
/// A file's bytes and its modification time (Unix ms) when known.
type Dated = (Vec<u8>, Option<u64>);

struct Stager<'a> {
    root: &'a Path,
    config: PathBuf,
    donor: &'a Donor,
    donor_config: PathBuf,
    backup: Option<(&'a Path, &'a Manifest)>,
    staged: PathBuf,
    stamp: String,
    hook: Hook<'a>,
    entries: Vec<PlanEntry>,
    skipped: Vec<SkippedFile>,
    /// 1.x's plays the history gained.
    plays_added: u64,
}

fn stage(
    root: &Path,
    backup: Option<(&Path, &Manifest)>,
    donor: &Donor,
    partial: &Path,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<Plan, String> {
    let staged = partial.join(STAGED_DIR);
    fs::create_dir_all(&staged).map_err(|e| named(&staged, e))?;
    let mut stager = Stager {
        root,
        config: config_dir(root),
        donor,
        donor_config: config_dir(&donor.root),
        backup,
        staged,
        stamp: stamp(now),
        hook,
        entries: Vec::new(),
        skipped: Vec::new(),
        plays_added: 0,
    };
    stager.settings()?;
    stager.session("session.json")?;
    stager.session("session.parked.json")?;
    stager.history()?;
    stager.unions()?;
    stager.donor_only()?;
    stager.backup_sets()?;

    let shown = donor.root.display().to_string();
    let (outcome, preview_root, set_aside) = match donor.kind {
        DonorKind::Preview => (Outcome::Adopted, Some(shown), None),
        DonorKind::SetAside => (Outcome::TakenBack, None, Some(shown)),
    };
    let mut marker = new_marker(
        outcome,
        now,
        backup.map(|(dir, _)| dir.display().to_string()),
        preview_root,
    );
    marker.set_aside = set_aside;
    marker.since = Some(donor.since.clone());
    if donor.kind == DonorKind::SetAside {
        marker.plays_added = stager.plays_added;
    }
    marker.files = stager
        .entries
        .iter()
        .map(|entry| entry.target.clone())
        .collect();
    // 1.x files left in place as they were (the ones merged are in `files`).
    marker.kept = match backup {
        Some((_, manifest)) => KEPT
            .iter()
            .filter(|name| manifest.files.iter().any(|entry| entry.path == **name))
            .map(|name| relative(root, &under(&stager.config, name)))
            .filter(|shown| !marker.files.contains(shown))
            .collect(),
        None => Vec::new(),
    };
    marker.skipped = stager.skipped;
    let plan = Plan {
        version: PLAN_VERSION,
        created_at: rfc3339_utc(now),
        backup_dir: marker.backup_dir.clone(),
        marker,
        entries: stager.entries,
    };
    let bytes = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
    let path = partial.join(PLAN_FILE);
    write_new_synced(&path, &bytes).map_err(|e| named(&path, e))?;
    hook(&Step::PlanWritten).map_err(|e| e.to_string())?;
    Ok(plan)
}

/// `YYYYMMDDTHHMMSSZ`, for the names of what is moved aside.
fn stamp(now: SystemTime) -> String {
    rfc3339_utc(now).replace(['-', ':'], "")
}

impl Stager<'_> {
    // ---- Reading the two sides ----

    /// The 1.x file `name` (relative to the config folder) from the backup,
    /// checked against its manifest, with the original's modification time.
    fn v1_bytes(&self, name: &str) -> Result<Option<Dated>, String> {
        let Some((dir, manifest)) = self.backup else {
            return Ok(None);
        };
        let Some(entry) = manifest.files.iter().find(|entry| entry.path == name) else {
            return Ok(None);
        };
        let path = under(dir, name);
        let bytes = fs::read(&path).map_err(|e| named(&path, e))?;
        if hex(&Sha256::digest(&bytes)) != entry.sha256 {
            return Err(format!("the backup's {name} changed since it was checked"));
        }
        Ok(Some((bytes, entry.mtime)))
    }

    /// The donor's file at `path`, with its modification time.
    fn donor_bytes(&self, path: &Path) -> Result<Option<Dated>, String> {
        let Some(bytes) = read_optional(path)? else {
            return Ok(None);
        };
        let mtime = fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(unix_millis);
        Ok(Some((bytes, mtime)))
    }

    /// Both sides of `name` (relative to the config folders), each through its
    /// reader. A donor's file that does not read is listed now; a 1.x one is
    /// returned for [`Self::settle`], which lists it once it is known whether
    /// the root's copy is replaced.
    fn read_both<T>(
        &mut self,
        name: &str,
        donor_parse: Parse<'_, T>,
        v1_parse: Parse<'_, T>,
    ) -> Result<(Side<T>, Side<T>), String> {
        fn decode<T>(bytes: Option<Dated>, parse: Parse<'_, T>) -> Side<T> {
            match bytes {
                None => Side::Absent,
                Some((bytes, mtime)) => match std::str::from_utf8(&bytes) {
                    Err(_) => Side::Unreadable(NOT_UTF8.to_string()),
                    Ok(text) => match parse(text) {
                        Ok(value) => Side::Read(value, mtime),
                        Err(reason) => Side::Unreadable(reason),
                    },
                },
            }
        }
        let donor_path = under(&self.donor_config, name);
        let donor = decode(self.donor_bytes(&donor_path)?, donor_parse);
        let v1 = decode(self.v1_bytes(name)?, v1_parse);
        if let Side::Unreadable(reason) = &donor {
            let file = self.donor_shown(&donor_path);
            tracing::warn!(%file, %reason, "the 2.0 copy is left out");
            self.skipped.push(SkippedFile {
                file,
                reason: reason.clone(),
            });
        }
        Ok((donor, v1))
    }

    /// List a 1.x file that did not read: the root's copy when it stays as it
    /// was, else the backup's (which then holds the only copy of it).
    fn settle(&mut self, name: &str, v1_reason: Option<String>, staged: bool) {
        let Some(reason) = v1_reason else {
            return;
        };
        let file = match (staged, self.backup) {
            (true, Some((dir, _))) => relative(self.root, &under(dir, name)),
            _ => relative(self.root, &under(&self.config, name)),
        };
        tracing::warn!(%file, %reason, "the 1.x copy is left out");
        self.skipped.push(SkippedFile { file, reason });
    }

    /// A donor's file named for the notice, starting with the donor's folder
    /// (`OxiTide Preview/config/config.toml`,
    /// `v2-set-aside-2026-12-19/config/config.toml`).
    fn donor_shown(&self, path: &Path) -> String {
        let base = self.donor.root.parent().unwrap_or(&self.donor.root);
        relative(base, path)
    }

    // ---- Writing into the staging folder ----

    fn staged_path(&self, target: &str) -> PathBuf {
        under(&self.staged, target)
    }

    /// Where something found at `target` goes: `<name>.replaced-<stamp>`, with
    /// `-2`, `-3`… while that (or a SQLite companion of it) is taken.
    fn aside_for(&self, target: &str) -> Result<String, String> {
        for n in 1..=999u32 {
            let name = if n == 1 {
                format!("{target}.replaced-{}", self.stamp)
            } else {
                format!("{target}.replaced-{}-{n}", self.stamp)
            };
            if !present(&under(self.root, &name), EntryKind::Database)? {
                return Ok(name);
            }
        }
        Err(format!("no free name to keep {target}"))
    }

    /// The backup's copy of the root file at `target`, when there is one.
    fn replaced(&self, target: &Path) -> Option<Replaced> {
        let (_, manifest) = self.backup?;
        let rel = target.strip_prefix(&self.config).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        manifest
            .files
            .iter()
            .find(|entry| entry.path == rel)
            .map(|entry| Replaced {
                path: rel,
                sha256: entry.sha256.clone(),
            })
    }

    /// Stage `bytes` for the root file `name` (relative to the config folder).
    fn stage_config_file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let target = under(&self.config, name);
        let rel = relative(self.root, &target);
        let staged = self.staged_path(&rel);
        create_parent(&staged)?;
        write_new_synced(&staged, bytes).map_err(|e| named(&staged, e))?;
        let entry = PlanEntry {
            sha256: Some(hex(&Sha256::digest(bytes))),
            replaces: self.replaced(&target),
            aside: self.aside_for(&rel)?,
            target: rel.clone(),
            kind: EntryKind::File,
        };
        self.entries.push(entry);
        (self.hook)(&Step::Staged(rel)).map_err(|e| e.to_string())
    }

    // ---- The file plan ----

    /// M7-D3: the preview's settings, with 1.x's value for each field the
    /// preview import reset and the preview still holds as the import set it.
    /// Set-aside settings are 2.0's own, so they come back byte for byte.
    /// A file there that does not read (or none) gives 1.x's, migrated as T59
    /// does.
    fn settings(&mut self) -> Result<(), String> {
        const NAME: &str = "config.toml";
        let parse = |text: &str| -> Result<(Config, String), String> {
            let config = Config::parse(text).map_err(|_| UNREADABLE.to_string())?;
            Ok((config, text.to_string()))
        };
        let (donor, v1) = self.read_both(NAME, &parse, &parse)?;
        let v1_reason = v1.reason();
        let v1_value = v1.value();
        let result = match donor {
            Side::Read((_, text), _) if self.donor.kind == DonorKind::SetAside => Some(text),
            Side::Read((preview, _), _) => {
                // A 1.x install without a config file that reads ran on its
                // defaults (1.x moved an unreadable one aside).
                let (v1, legacy) = match v1_value {
                    Some((config, text)) => (config, legacy_exclusive(&text)),
                    None => (v1_defaults(), false),
                };
                Some(adopt_settings(preview, &v1, legacy).to_toml()?)
            }
            Side::Absent | Side::Unreadable(_) => match v1_value {
                Some((config, _)) => Some(config.to_toml()?),
                None => None,
            },
        };
        let staged = match result {
            Some(text) => {
                self.stage_config_file(NAME, text.as_bytes())?;
                true
            }
            None => false,
        };
        self.settle(NAME, v1_reason, staged);
        Ok(())
    }

    /// M7-D4: the queue from whichever side wrote it last. 1.x's time is the
    /// original's, from the backup's manifest (so a re-run decides the same);
    /// a manifest without it counts as older. A side that does not read gives
    /// way to the other.
    ///
    /// Coming back from 1.x, its file can be newer without 1.x having a queue to
    /// offer: going back put an old one there (a copy, with the time of the
    /// copying), or 1.x was only opened and saved an empty one. Neither replaces
    /// the queue 2.0 had.
    fn session(&mut self, name: &str) -> Result<(), String> {
        let (donor, v1) = self.read_both(name, &parse_session, &parse_session)?;
        let nothing_saved = self.donor.kind == DonorKind::SetAside
            && (matches!(&v1, Side::Read(session, _) if session.queue.is_empty())
                || self.is_put_back_copy(name)?);
        let donor_newer = nothing_saved || donor.mtime() >= v1.mtime();
        let v1_reason = v1.reason();
        let (first, second) = if donor_newer {
            (donor.value(), v1.value())
        } else {
            (v1.value(), donor.value())
        };
        let staged = match first.or(second) {
            Some(session) => {
                let text = crate::session::encode(&session)?;
                self.stage_config_file(name, text.as_bytes())?;
                true
            }
            None => false,
        };
        self.settle(name, v1_reason, staged);
        Ok(())
    }

    /// Whether 1.x's `name` is still the file going back put there: the same
    /// bytes as in an earlier 1.x backup, which is where that copy came from.
    fn is_put_back_copy(&self, name: &str) -> Result<bool, String> {
        let Some((dir, manifest)) = self.backup else {
            return Ok(false);
        };
        let Some(entry) = manifest.files.iter().find(|entry| entry.path == name) else {
            return Ok(false);
        };
        for earlier in complete_backups(self.root)? {
            if earlier == dir {
                continue;
            }
            // One that does not read says nothing; the file's time then decides.
            let Some(bytes) = read_optional(&earlier.join(MANIFEST_FILE))? else {
                continue;
            };
            let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes) else {
                continue;
            };
            if manifest
                .files
                .iter()
                .any(|file| file.path == name && file.sha256 == entry.sha256)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// M7-D2: the donor's plays (complete lines only: the preview may be
    /// appending), plus 1.x's that started at or after the donor's
    /// `since_secs`, without the ones the donor has (same track, same start),
    /// in time order. Each side is all or nothing: one that does not read is
    /// never half-merged.
    fn history(&mut self) -> Result<(), String> {
        const NAME: &str = "history.jsonl";
        let donor_parse = |text: &str| crate::history::parse_file(complete_lines(text));
        let (donor, v1) = self.read_both(NAME, &donor_parse, &crate::history::parse_file)?;
        let since = self.donor.since_secs;
        let v1_reason = v1.reason();
        let mut merged = |donor: Vec<HistoryRecord>, v1: Vec<HistoryRecord>| {
            let had = donor.len();
            let records = merge_history(donor, v1, since);
            self.plays_added = (records.len() - had) as u64;
            records
        };
        let records = match (donor, v1.value()) {
            (Side::Read(donor, _), Some(v1)) => Some(merged(donor, v1)),
            // No history there: none was kept (clearing it removes the file),
            // so only 1.x's newer plays come over.
            (Side::Absent, Some(v1)) => Some(merged(Vec::new(), v1)),
            // The donor's history does not read: 1.x's, migrated as T59 does.
            (Side::Unreadable(_), Some(v1)) => Some(v1),
            (Side::Read(donor, _), None) => Some(donor),
            (_, None) => None,
        };
        let staged = match records {
            Some(records) => {
                let text = crate::history::encode_file(&records)?;
                self.stage_config_file(NAME, text.as_bytes())?;
                true
            }
            None => false,
        };
        self.settle(NAME, v1_reason, staged);
        Ok(())
    }

    /// Track flags (both sides, M7-D2), the JSON caches (the donor's plus
    /// 1.x's entries it lacks) and the learned device capabilities (M7-D5).
    fn unions(&mut self) -> Result<(), String> {
        self.union(
            "cache/track_flags.json",
            &crate::track_flags::parse_file,
            crate::track_flags::union,
            crate::track_flags::encode_file,
        )?;
        self.union(
            "cache/lyrics.json",
            &crate::lyrics::parse_file,
            crate::lyrics::fill_missing,
            crate::lyrics::encode_file,
        )?;
        self.union(
            "cache/palettes.json",
            &crate::artwork::parse_file,
            crate::artwork::fill_missing,
            |cache| crate::artwork::encode_file(cache.palettes()),
        )?;
        self.union(
            "cache/album_dates.json",
            &crate::album_dates::parse_file,
            crate::album_dates::fill_missing,
            crate::album_dates::encode_file,
        )?;
        self.union(
            "device_caps.json",
            &crate::device_caps::parse_file,
            crate::device_caps::union,
            crate::device_caps::encode_file,
        )
    }

    /// Both sides through `combine` (the donor first); one side alone as it is.
    fn union<T>(
        &mut self,
        name: &str,
        parse: Parse<'_, T>,
        combine: impl FnOnce(T, T) -> T,
        encode: impl FnOnce(&T) -> Result<String, String>,
    ) -> Result<(), String> {
        let parse = |text: &str| parse(text).map_err(fixed_reason);
        let (donor, v1) = self.read_both(name, &parse, &parse)?;
        let v1_reason = v1.reason();
        let value = match (donor.value(), v1.value()) {
            (Some(donor), Some(v1)) => Some(combine(donor, v1)),
            (one, other) => one.or(other),
        };
        let staged = match value {
            Some(value) => {
                let text = encode(&value)?;
                self.stage_config_file(name, text.as_bytes())?;
                true
            }
            None => false,
        };
        self.settle(name, v1_reason, staged);
        Ok(())
    }

    /// M7-D5, from the donor alone: `library.db` (with its degraded marker,
    /// which only means anything beside it), `local.db`, and 2.0's small files.
    /// Never `import.json`, `cast.json` (a cast long over),
    /// `tidal_session.json` (it goes with the sign-in in the keyring, which 1.x
    /// used last), logs, thumbnails or the audio cache.
    fn donor_only(&mut self) -> Result<(), String> {
        let library = self.stage_database(
            &self.donor_config.join(LIBRARY_FILE),
            &self.config.join(LIBRARY_FILE),
        )?;
        if library {
            let marker = crate::library::DEGRADED_MARKER_FILE;
            if let Some((bytes, _)) = self.donor_bytes(&self.donor_config.join(marker))? {
                self.stage_config_file(marker, &bytes)?;
            }
        }
        let shared = match self.donor.kind {
            DonorKind::Preview => &[],
            DonorKind::SetAside => SET_ASIDE_FILES,
        };
        for name in V2_FILES.iter().chain(shared) {
            let Some((mut bytes, _)) = self.donor_bytes(&self.donor_config.join(name))? else {
                continue;
            };
            if name.ends_with(".jsonl") {
                // The preview may be appending: whole lines only.
                let end = bytes.iter().rposition(|byte| *byte == b'\n');
                bytes.truncate(end.map_or(0, |end| end + 1));
            }
            self.stage_config_file(name, &bytes)?;
        }
        let local = oxitide_local::index::DATABASE_FILE_NAME;
        self.stage_database(&self.donor.root.join(local), &self.root.join(local))?;
        Ok(())
    }

    /// Whether a copy was staged. A damaged database is left out and listed.
    fn stage_database(&mut self, source: &Path, target: &Path) -> Result<bool, String> {
        let rel = relative(self.root, target);
        let staged = self.staged_path(&rel);
        create_parent(&staged)?;
        let copied = match self.donor.kind {
            DonorKind::Preview => copy_database(source, &staged),
            DonorKind::SetAside => copy_closed_database(source, &staged),
        };
        match copied {
            Ok(false) => Ok(false),
            Ok(true) => {
                let (_, sha256) = hash_file(&staged)?;
                let entry = PlanEntry {
                    sha256: Some(sha256),
                    replaces: None,
                    aside: self.aside_for(&rel)?,
                    target: rel.clone(),
                    kind: EntryKind::Database,
                };
                self.entries.push(entry);
                (self.hook)(&Step::Staged(rel)).map_err(|e| e.to_string())?;
                Ok(true)
            }
            Err(CopyError::Damaged) => {
                remove_staged_database(&staged);
                let file = self.donor_shown(source);
                tracing::warn!(%file, "the database is damaged; left out");
                self.skipped.push(SkippedFile {
                    file,
                    reason: DAMAGED.to_string(),
                });
                Ok(false)
            }
            Err(CopyError::Failed(message)) => Err(message),
        }
    }

    /// The donor's complete backup sets, each checked as a restore would
    /// check it (on the copy), and only under a name the root does not hold.
    /// A set that is not complete (or that the preview removes meanwhile) is
    /// left out: the donor's folder keeps it.
    fn backup_sets(&mut self) -> Result<(), String> {
        let from = self.donor.root.join(BACKUPS_DIR);
        let entries = match fs::read_dir(&from) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(named(&from, e)),
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| crate::library::is_set_name(name))
            .collect();
        names.sort();
        for name in names {
            let rel = format!("{BACKUPS_DIR}/{name}");
            if exists(&under(self.root, &rel))? {
                tracing::info!(set = %name, "a backup set of that name is already here; the other is left");
                continue;
            }
            let staged = self.staged_path(&rel);
            match copy_set(&from.join(&name), &staged) {
                Ok(()) => {
                    self.entries.push(PlanEntry {
                        sha256: None,
                        replaces: None,
                        aside: self.aside_for(&rel)?,
                        target: rel.clone(),
                        kind: EntryKind::Folder,
                    });
                    (self.hook)(&Step::Staged(rel)).map_err(|e| e.to_string())?;
                }
                Err(reason) => {
                    let _ = fs::remove_dir_all(&staged);
                    tracing::warn!(set = %name, %reason, "a backup set is not complete; left out");
                }
            }
        }
        Ok(())
    }
}

/// The text through its last newline: what a file being appended to holds whole.
fn complete_lines(text: &str) -> &str {
    text.rfind('\n').map_or("", |end| &text[..=end])
}

/// 1.x's settings when it had no config file that reads: its defaults, with
/// 1.x's own remote port (this build's default is the preview's in a preview
/// build).
fn v1_defaults() -> Config {
    let mut config = Config::default();
    config.remote.port = crate::identity::RELEASE.remote_port;
    config
}

/// Whether the text still holds the old global `[audio] exclusive = true`,
/// which `Config::parse` moves onto the selected device's mode. The preview
/// import cleared it without that move, so the device has no entry there.
fn legacy_exclusive(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| value.get("audio")?.get("exclusive")?.as_bool())
        .unwrap_or(false)
}

/// M7-D3 over two parsed configs. Each field `import.rs`'s
/// `reset_imported_settings` sets takes 1.x's value while the preview still
/// holds the value the import set: compared with the preview identity's
/// values (its remote port), and per device for the modes. A whole `[hotkeys]`
/// table is one field: taking some chords from each side could bind one chord
/// twice. `v1_legacy_exclusive` is 1.x's old global exclusive switch (see
/// [`legacy_exclusive`]).
pub(super) fn adopt_settings(preview: Config, v1: &Config, v1_legacy_exclusive: bool) -> Config {
    let mut config = preview;
    if config.cache.dir.is_empty() {
        config.cache.dir = v1.cache.dir.clone();
    }
    if !config.remote.enabled {
        config.remote.enabled = v1.remote.enabled;
    }
    if config.remote.port == crate::identity::PREVIEW.remote_port {
        config.remote.port = v1.remote.port;
    }
    if config.hotkeys == HotkeysConfig::default() {
        config.hotkeys = v1.hotkeys.clone();
    }
    if !config.scrobbling.lastfm_enabled {
        config.scrobbling.lastfm_enabled = v1.scrobbling.lastfm_enabled;
    }
    if !config.scrobbling.listenbrainz_enabled {
        config.scrobbling.listenbrainz_enabled = v1.scrobbling.listenbrainz_enabled;
    }
    if !config.integrations.discord {
        config.integrations.discord = v1.integrations.discord;
    }
    if config.audio.output_device.is_empty() {
        config.audio.output_device = v1.audio.output_device.clone();
    }
    // The import set the old switch to off without moving it onto 1.x's
    // selected device, so that device's mode counts as reset to shared.
    if v1_legacy_exclusive {
        config
            .audio
            .devices
            .entry(v1.audio.output_device.clone())
            .or_default();
    }
    // Every other device the preview does not list (forgotten there, or added
    // in 1.x after the import) is not brought back: the list is a preview
    // setting.
    for (id, prefs) in config.audio.devices.iter_mut() {
        if prefs.mode == OutputMode::Shared {
            if let Some(theirs) = v1.audio.devices.get(id) {
                prefs.mode = theirs.mode;
            }
        }
    }
    config
}

fn parse_session(text: &str) -> Result<crate::session::Session, String> {
    crate::session::parse(text).map_err(|error| match error {
        crate::session::SessionReadError::Unsupported(version) => {
            format!("unsupported version {version}")
        }
        crate::session::SessionReadError::Malformed(_) => UNREADABLE.to_string(),
    })
}

/// A cache reader's error as fixed text: a version mismatch names the version,
/// anything else (a parser message could quote the file) is "did not read".
fn fixed_reason(error: String) -> String {
    match error.strip_prefix("unsupported version ") {
        Some(version) if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) => {
            error
        }
        _ => UNREADABLE.to_string(),
    }
}

/// The donor's records, plus 1.x's that started at or after `since` and that
/// the donor does not hold (same track ref, same start), sorted by start
/// (stable, so each side's order is kept within a second).
pub(super) fn merge_history(
    preview: Vec<HistoryRecord>,
    v1: Vec<HistoryRecord>,
    since: i64,
) -> Vec<HistoryRecord> {
    let mut seen: HashSet<(TrackRef, i64)> = preview
        .iter()
        .map(|record| (record.track_id.clone(), record.started_at))
        .collect();
    let mut merged = preview;
    for record in v1 {
        if record.started_at >= since && seen.insert((record.track_id.clone(), record.started_at)) {
            merged.push(record);
        }
    }
    merged.sort_by_key(|record| record.started_at);
    merged
}

fn create_parent(path: &Path) -> Result<(), String> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent).map_err(|e| named(parent, e)),
        None => Ok(()),
    }
}

// ---- SQLite copies ---------------------------------------------------------------

enum CopyError {
    /// The source is damaged (it does not read as a database, or the copy
    /// fails its check). Left out and listed.
    Damaged,
    /// Anything else (a lock held too long, the disk, a database that kept
    /// changing): the run stops and the next start tries again.
    Failed(String),
}

/// How often a copy is tried while the source changes under it.
const COPY_ATTEMPTS: u32 = 5;

/// What is beside a database: nothing (no process has it open), the WAL pair
/// (open, or left by a process that stopped), or anything else (a moment in a
/// connection's opening or closing, or a hot rollback journal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Companions {
    Quiet,
    Open,
    Unsettled,
}

fn companions(path: &Path) -> Result<Companions, CopyError> {
    let has = |suffix: &str| exists(&sidecar(path, suffix)).map_err(CopyError::Failed);
    Ok(match (has("-wal")?, has("-shm")?, has("-journal")?) {
        (false, false, false) => Companions::Quiet,
        (true, true, false) => Companions::Open,
        _ => Companions::Unsettled,
    })
}

/// Copy the database at `source` to `staged` through SQLite, never writing
/// beside the source. `Ok(false)` when there is no database.
///
/// A database no process has open (nothing beside it) is read as `immutable`:
/// SQLite takes no lock and creates no file. (An ordinary read-only connection
/// would create `-wal` and `-shm` beside a WAL database.) The source is checked
/// again afterwards; when it changed meanwhile (the preview started), the copy,
/// and its verdict, are thrown away and made again. A database that is open
/// (its `-wal` and `-shm` are there: the preview is running, or stopped without
/// closing it) is read through an ordinary read-only connection, which reads the
/// `-wal` the preview may not have checkpointed yet and takes SQLite's shared
/// read lock in the `-shm`, as the preview's own readers do; the database and
/// its `-wal` are never written. Any other state is waited out, then left to
/// the next start.
fn copy_database(source: &Path, staged: &Path) -> Result<bool, CopyError> {
    match fs::symlink_metadata(source) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(CopyError::Failed(named(source, e))),
    }
    for attempt in 0..COPY_ATTEMPTS {
        remove_staged_database(staged);
        match companions(source)? {
            Companions::Quiet => {
                let uri = immutable_uri(source).ok_or_else(|| {
                    CopyError::Failed(format!(
                        "{}: not a path SQLite can open without writing beside it",
                        source.display()
                    ))
                })?;
                let before = stat(source);
                let copied = vacuum_into(&uri, true, staged).and_then(|()| check_copy(staged));
                let unchanged = before.is_some()
                    && stat(source) == before
                    && companions(source)? == Companions::Quiet;
                if unchanged {
                    return copied.map(|()| true);
                }
                tracing::info!("the preview's database changed while it was copied; copying again");
            }
            Companions::Open => {
                let path = source
                    .to_str()
                    .ok_or_else(|| CopyError::Failed(format!("{}: not UTF-8", source.display())))?;
                vacuum_into(path, false, staged)?;
                check_copy(staged)?;
                return Ok(true);
            }
            Companions::Unsettled => {}
        }
        std::thread::sleep(Duration::from_millis(100 * u64::from(attempt + 1)));
    }
    remove_staged_database(staged);
    Err(CopyError::Failed(format!(
        "{}: the database kept changing while it was copied",
        source.display()
    )))
}

/// Copy a database nothing else opens (a set-aside one). The files are copied as
/// they are, and the copy is opened: SQLite then applies the `-wal` (or rolls back
/// the `-journal`) that 2.0 left when it did not close the file. The `-shm` is
/// only an index of the `-wal` and is made again. The source is only read.
fn copy_closed_database(source: &Path, staged: &Path) -> Result<bool, CopyError> {
    match fs::symlink_metadata(source) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(CopyError::Failed(named(source, e))),
    }
    remove_staged_database(staged);
    for suffix in ["", "-wal", "-journal"] {
        let from = sidecar(source, suffix);
        if exists(&from).map_err(CopyError::Failed)? {
            copy_file(&from, &sidecar(staged, suffix)).map_err(CopyError::Failed)?;
        }
    }
    check_copy(staged).map(|()| true)
}

fn vacuum_into(source: &str, immutable: bool, staged: &Path) -> Result<(), CopyError> {
    let target = staged
        .to_str()
        .ok_or_else(|| CopyError::Failed(format!("{}: not UTF-8", staged.display())))?;
    let failed = |error: rusqlite::Error| {
        if is_damage(&error) {
            CopyError::Damaged
        } else {
            CopyError::Failed(format!(
                "the preview's database could not be copied: {error}"
            ))
        }
    };
    let mut flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if immutable {
        flags |= OpenFlags::SQLITE_OPEN_URI;
    }
    let connection = Connection::open_with_flags(source, flags).map_err(failed)?;
    connection
        .busy_timeout(oxitide_local::db::BUSY_TIMEOUT)
        .map_err(failed)?;
    connection
        .execute("VACUUM INTO ?1", [target])
        .map_err(failed)?;
    Ok(())
}

/// The copy as one file in rollback mode (no `-wal` to carry), passing
/// `quick_check`, synced, with nothing left beside it.
fn check_copy(staged: &Path) -> Result<(), CopyError> {
    let failed = |error: rusqlite::Error| {
        if is_damage(&error) {
            CopyError::Damaged
        } else {
            CopyError::Failed(format!("the database copy could not be checked: {error}"))
        }
    };
    {
        let connection = Connection::open_with_flags(
            staged,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(failed)?;
        let mode: String = connection
            .pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))
            .map_err(failed)?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(CopyError::Failed(format!(
                "the database copy stayed in {mode} mode"
            )));
        }
        let first: String = connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(failed)?;
        if first != "ok" {
            return Err(CopyError::Damaged);
        }
    }
    if DB_SIDECARS[1..]
        .iter()
        .any(|suffix| sidecar(staged, suffix).exists())
    {
        return Err(CopyError::Failed(
            "the database copy left a companion file".to_string(),
        ));
    }
    OpenOptions::new()
        .write(true)
        .open(staged)
        .and_then(|file| file.sync_all())
        .map_err(|e| CopyError::Failed(named(staged, e)))
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn stat(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// `file:///C:/…?immutable=1` (Windows), `file:////server/share/…?immutable=1`
/// (a UNC path) or `file:///home/…?immutable=1`, with everything but unreserved
/// characters percent-encoded. `None` for a relative path.
pub(super) fn immutable_uri(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    // Windows' verbatim forms name the same files.
    let text = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    };
    let text = text.replace('\\', "/");
    let bytes = text.as_bytes();
    let prefix = if bytes.starts_with(b"//") && bytes.get(2).is_some_and(|b| *b != b'/') {
        // A UNC path: an empty authority, and a path that starts with `//`.
        "file://"
    } else if bytes.first() == Some(&b'/') && bytes.get(1) != Some(&b'/') {
        "file://"
    } else if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":/" {
        "file:///"
    } else {
        return None;
    };
    let mut uri = String::from(prefix);
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':') {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    Some(uri)
}

/// `<path>-wal` and the like.
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// A staged database and anything SQLite left beside it: the run's own files.
fn remove_staged_database(staged: &Path) {
    for suffix in DB_SIDECARS {
        let _ = fs::remove_file(sidecar(staged, suffix));
    }
}

/// Copy one preview backup set (finished folders the preview never changes,
/// only removes): the files its manifest lists, each checked against it as it
/// is read, then the manifest; then the copy is checked as a restore would
/// check it. The reason is fixed text.
fn copy_set(from: &Path, to: &Path) -> Result<(), String> {
    use crate::library::backup::{Manifest as SetManifest, MANIFEST_FILE as SET_MANIFEST};
    let manifest_bytes = fs::read(from.join(SET_MANIFEST)).map_err(|_| "no manifest")?;
    let manifest: SetManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| "the manifest did not read")?;
    fs::create_dir_all(to).map_err(|e| named(to, e))?;
    for entry in &manifest.files {
        let plain = !entry.name.is_empty()
            && entry.name != SET_MANIFEST
            && !entry.name.contains(['/', '\\', ':'])
            && entry.name != "."
            && entry.name != "..";
        if !plain {
            return Err("the manifest names an unsafe path".to_string());
        }
        let bytes = fs::read(from.join(&entry.name)).map_err(|_| "a file is missing")?;
        if bytes.len() as u64 != entry.bytes || hex(&Sha256::digest(&bytes)) != entry.sha256 {
            return Err("a file does not match the manifest".to_string());
        }
        let target = to.join(&entry.name);
        write_new_synced(&target, &bytes).map_err(|e| named(&target, e))?;
    }
    let target = to.join(SET_MANIFEST);
    write_new_synced(&target, &manifest_bytes).map_err(|e| named(&target, e))?;
    crate::library::check_set_folder(to)?;
    if holds_unlisted(to, &manifest)? {
        return Err("the check left a file in the copy".to_string());
    }
    Ok(())
}

/// Whether the set folder holds anything its manifest does not list.
fn holds_unlisted(dir: &Path, manifest: &crate::library::backup::Manifest) -> Result<bool, String> {
    for entry in fs::read_dir(dir).map_err(|e| named(dir, e))? {
        let entry = entry.map_err(|e| named(dir, e))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let listed = name == crate::library::backup::MANIFEST_FILE
            || manifest.files.iter().any(|file| file.name == name);
        if !listed {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---- Apply and undo --------------------------------------------------------------

fn journal_files(root: &Path) -> PathBuf {
    root.join(JOURNAL_DIR).join(STAGED_DIR)
}

/// Whether anything is at `path` (for a database, any companion too).
fn present(path: &Path, kind: EntryKind) -> Result<bool, String> {
    if kind != EntryKind::Database {
        return exists(path);
    }
    for suffix in DB_SIDECARS {
        if exists(&sidecar(path, suffix))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Rename `from` to `to` only where nothing is: a rename over an existing file
/// replaces it on every system, and nothing may be lost.
fn rename_new(from: &Path, to: &Path) -> Result<(), String> {
    if exists(to)? {
        return Err(format!("{} already exists", to.display()));
    }
    rename_retrying(from, to).map_err(|e| named(to, e))
}

/// Move a database and its companions as one; a companion that fails to move
/// puts the others back. Never over something that exists.
fn move_database(from: &Path, to: &Path) -> Result<(), String> {
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for suffix in DB_SIDECARS {
        let source = sidecar(from, suffix);
        if !exists(&source)? {
            continue;
        }
        let target = sidecar(to, suffix);
        if let Err(error) = rename_new(&source, &target) {
            for (back_from, back_to) in moved.iter().rev() {
                let _ = fs::rename(back_to, back_from);
            }
            return Err(error);
        }
        moved.push((source, target));
    }
    Ok(())
}

fn apply_one(root: &Path, entry: &PlanEntry, hook: Hook<'_>) -> Result<(), String> {
    let staged = under(&journal_files(root), &entry.target);
    let target = under(root, &entry.target);
    let aside = under(root, &entry.aside);
    if !exists(&staged)? {
        // Placed before the process stopped.
        return Ok(());
    }
    if let Some(sha256) = &entry.sha256 {
        if hash_file(&staged)?.1 != *sha256 {
            return Err(format!("the staged {} changed", entry.target));
        }
    }
    create_parent(&target)?;
    match entry.kind {
        EntryKind::Database => {
            if present(&target, EntryKind::Database)? {
                move_database(&target, &aside)?;
            }
            rename_new(&staged, &target)?;
        }
        EntryKind::File => {
            let replaceable = match &entry.replaces {
                Some(replaced) if exists(&target)? => hash_file(&target)?.1 == replaced.sha256,
                _ => false,
            };
            if replaceable {
                // The backup holds exactly this file (checked when it was
                // chosen, and again when it was read).
                rename_retrying(&staged, &target).map_err(|e| named(&target, e))?;
            } else {
                if exists(&target)? {
                    rename_new(&target, &aside)?;
                }
                rename_new(&staged, &target)?;
            }
        }
        EntryKind::Folder => rename_new(&staged, &target)?,
    }
    if let Some(parent) = target.parent() {
        sync_dir(parent);
    }
    hook(&Step::Applied(entry.target.clone())).map_err(|e| e.to_string())
}

/// Undo every entry, last first, from what is on disk: an entry whose staged
/// file is gone was placed (it goes back into the journal, if it is still what
/// was placed), and what it displaced comes back from its aside name or, for a
/// replaced 1.x file, from the backup. Returns whether everything undid.
fn roll_back(root: &Path, plan: &Plan) -> bool {
    let mut complete = true;
    for entry in plan.entries.iter().rev() {
        if let Err(error) = undo_one(root, plan, entry) {
            complete = false;
            tracing::error!(target = %entry.target, "the adoption could not be undone: {error}");
        }
    }
    complete
}

fn undo_one(root: &Path, plan: &Plan, entry: &PlanEntry) -> Result<(), String> {
    let staged = under(&journal_files(root), &entry.target);
    let target = under(root, &entry.target);
    let aside = under(root, &entry.aside);
    let placed = !exists(&staged)?;
    if placed && exists(&target)? {
        if let Some(sha256) = &entry.sha256 {
            if hash_file(&target)?.1 != *sha256 {
                return Err("it changed after it was placed".to_string());
            }
        }
        if entry.kind == EntryKind::Database
            && DB_SIDECARS[1..]
                .iter()
                .any(|suffix| sidecar(&target, suffix).exists())
        {
            return Err("the database was opened after it was placed".to_string());
        }
        create_parent(&staged)?;
        rename_new(&target, &staged)?;
    }
    if present(&aside, entry.kind)? && !present(&target, entry.kind)? {
        return match entry.kind {
            EntryKind::Database => move_database(&aside, &target),
            _ => rename_new(&aside, &target),
        };
    }
    if placed && !exists(&target)? {
        if let (Some(replaced), Some(dir)) = (&entry.replaces, &plan.backup_dir) {
            let path = under(Path::new(dir), &replaced.path);
            let bytes = fs::read(&path).map_err(|e| named(&path, e))?;
            if hex(&Sha256::digest(&bytes)) != replaced.sha256 {
                return Err("the backup's copy changed".to_string());
            }
            write_atomic(&target, &bytes, &super::no_hook, &entry.target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
