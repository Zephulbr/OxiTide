//! The release build's first run (plan `2026-11-29-v2-m7-migration.md`, T59;
//! spec V2-D4, V2-D16): the 1.x data in the release root becomes 2.0's.
//!
//! The order is fixed, and data safety comes first:
//!
//! 1. `migration.json` present: nothing runs, ever again.
//! 2. No 1.x file in the root: `migration.json` says `fresh`.
//! 3. **Backup (M7-D1).** The whole config folder, except the audio cache, is
//!    copied into `config.v1-backup-<YYYY-MM-DD>.partial` in the data root, with
//!    a `manifest.json` of each file's size and SHA-256. The manifest and every
//!    copy are read back and compared, and only then is the folder renamed
//!    `config.v1-backup-<YYYY-MM-DD>` (`-2`, `-3`… when the name is taken). If
//!    that fails, nothing in the root has changed and nothing else runs.
//! 4. **Migration.** Every file is read **from the backup** by its module's
//!    tolerant reader and written into the root by its 2.0 writer, through
//!    `<name>.tmp`, `fsync` and a rename. A file that does not read is left as it
//!    is and recorded. `migration.json` is written last.
//!
//! A crash at any point re-runs to the same result: a backup that was not
//! renamed is an incomplete copy (removed and made again); a complete backup is
//! reused when the root still holds what it holds (each file byte for byte, or
//! read the same through its reader, which is what the migration writes), and a
//! new one is taken when the root changed since (a failed run lets the app start
//! on the root, and it writes there). Nothing the app did not make here is ever
//! deleted: no 1.x file, no backup, nothing in the preview root.
//!
//! **Preview adoption (T60, `adopt.rs`).** With a preview root that has an
//! `import.json`, step 4 is an adoption instead: the preview's data, plus what
//! 1.x wrote since, staged beside the root, committed, then applied (M7-D2 to
//! M7-D6). The backup still comes first when the root holds any 1.x file. The
//! preview root is only ever read. A preview root without `import.json` is not
//! one to adopt: the 1.x files are migrated in place, and `migration.json` names
//! the preview root that was left as it was.
//!
//! **Coming back to 2.0 (BK-D5, `adopt.rs`).** OxiTide 1.2.1 moves 2.0's data into
//! `v2-set-aside-<date>` when it goes back to 1.x. The first run that finds such a
//! folder takes the newest one's data back the same way: 2.0's data, plus the
//! plays 1.x recorded since. It comes before the preview, whose data 2.0 had
//! already adopted. The folder is only ever read, and kept. A going back that
//! stopped halfway is finished first (`going_back::apply`).

mod adopt;

use std::cell::RefCell;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::import::{civil_from_days, config_dir, relative, rfc3339_utc, SkippedFile};

/// Written last into the data root; its presence means the first run is done.
pub const MARKER_FILE: &str = "migration.json";
pub const MARKER_VERSION: u32 = 1;
/// Held (an OS lock, released when the process ends) while a run changes
/// files, so a second process started at the same time leaves them alone.
const LOCK_FILE: &str = "migration.lock";
/// Every file and folder a run makes in the data root starts with this.
const RUN_FILE_PREFIX: &str = "migration.";
/// The backup folders' names: `config.v1-backup-<YYYY-MM-DD>[-<n>]`.
pub const BACKUP_PREFIX: &str = "config.v1-backup-";
const PARTIAL_SUFFIX: &str = ".partial";
const TMP_SUFFIX: &str = ".migrate.tmp";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const MANIFEST_VERSION: u32 = 1;

/// A file 2.0 writes in another shape than 1.x did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Config,
    Session,
    History,
    TrackFlags,
    Lyrics,
    Palettes,
}

/// 1.x files that are migrated, from `git show release/1.x` (config.rs,
/// session.rs, history.rs, track_flags.rs, lyrics.rs, artwork.rs). Relative to
/// the config directory, with `/`; in migration order.
const MIGRATED: &[(&str, Kind)] = &[
    ("config.toml", Kind::Config),
    ("session.json", Kind::Session),
    ("session.parked.json", Kind::Session),
    ("history.jsonl", Kind::History),
    ("cache/track_flags.json", Kind::TrackFlags),
    ("cache/lyrics.json", Kind::Lyrics),
    ("cache/palettes.json", Kind::Palettes),
];

/// 1.x files 2.0 reads in the shape 1.x wrote (`device_caps.json`,
/// `remote.json`, `tidal_session.json`, `album_dates.json`), or never reads
/// (`tidal-scheme.reg`, which `scheme.rs` imports once, and the `.bak` files a
/// module set aside). They stay as they are, and are in the backup.
const KEPT: &[&str] = &[
    "device_caps.json",
    "remote.json",
    "remote.json.bak",
    "tidal_session.json",
    "tidal-scheme.reg",
    "config.toml.bak",
    "session.json.bak",
    "session.parked.json.bak",
    "cache/album_dates.json",
];

/// `KEPT` files an adoption (T60) reads from the backup and merges: a backup is
/// reused only while the root still holds them byte for byte too.
const ADOPTION_READS: &[&str] = &["device_caps.json", "cache/album_dates.json"];

/// `migration.json`'s outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The preview root was adopted (T60).
    Adopted,
    /// The 1.x files were migrated in place.
    Migrated,
    /// 2.0's own data, set aside by 1.x, was taken back (BK-D5).
    TakenBack,
    /// No 1.x file was found; nothing was done.
    Fresh,
}

/// `migration.json`. Paths in `files`, `kept` and `skipped` are relative to the
/// data root, with `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub version: u32,
    pub outcome: Outcome,
    /// When the run finished, RFC 3339 UTC.
    pub at: String,
    pub app_version: String,
    /// The full path of the backup the run read from.
    #[serde(default)]
    pub backup_dir: Option<String>,
    /// `adopted`: the preview's `imported_at` (T60). `taken_back`: when 2.0
    /// last wrote the data that was taken back.
    #[serde(default)]
    pub since: Option<String>,
    /// A preview data root that was present: adopted with `adopted`, left as
    /// it was (it had no `import.json`) with `migrated`. Never written either
    /// way.
    #[serde(default)]
    pub preview_root: Option<String>,
    /// The full path of the `v2-set-aside-*` folder taken back (`taken_back`
    /// only). It is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_aside: Option<String>,
    /// How many of 1.x's plays were added to the history (`taken_back` only).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub plays_added: u64,
    /// Files rewritten in the 2.0 shape.
    #[serde(default)]
    pub files: Vec<String>,
    /// 1.x files whose shape 2.0 keeps, left as they were.
    #[serde(default)]
    pub kept: Vec<String>,
    /// Files that did not read, left as they were.
    #[serde(default)]
    pub skipped: Vec<SkippedFile>,
    /// Set by `dismiss_migration_notice`.
    #[serde(default)]
    pub dismissed_at: Option<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A backup folder's `manifest.json`. Paths are relative to the backup folder
/// (which mirrors the config folder), with `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub created_at: String,
    pub app_version: String,
    /// The config folder that was copied.
    pub from: String,
    pub files: Vec<ManifestEntry>,
    /// Entries left out (the audio cache, logs, the app's own run files).
    #[serde(default)]
    pub excluded: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// The original file's modification time when it was copied, in Unix
    /// milliseconds (T60: which side wrote the queue last, M7-D4). Absent in a
    /// manifest written before it, or when the OS did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub marker_path: PathBuf,
    pub marker: Marker,
}

/// Why a run stopped. `backup_dir` is the complete backup when the run got that
/// far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationError {
    pub message: String,
    pub backup_dir: Option<PathBuf>,
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// The points a run passes, for the tests' failure and crash injection.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// One file copied into the partial backup (its path in the backup).
    BackupFile(String),
    /// Every file copied, before the manifest.
    BackupCopied,
    /// The manifest written, before the read-back check and the rename.
    ManifestWritten,
    /// The backup renamed into place.
    BackupComplete,
    /// A `.tmp` written and synced, before its rename (the target's path,
    /// relative to the data root).
    TempWritten(String),
    /// One file migrated (relative to the data root).
    Migrated(String),
    /// Adoption: one file or folder staged (its target, relative to the root).
    Staged(String),
    /// Adoption: the plan written, before the journal is committed.
    PlanWritten,
    /// Adoption: the journal committed, before anything is applied.
    Committed,
    /// Adoption: one staged entry placed in the root.
    Applied(String),
    /// Every file migrated (or applied), before `migration.json`.
    BeforeMarker,
}

type Hook<'a> = &'a dyn Fn(&Step) -> io::Result<()>;

fn no_hook(_: &Step) -> io::Result<()> {
    Ok(())
}

/// Run the first run when `root` has no `migration.json` yet. `Ok(None)` means
/// nothing was done (an earlier run finished, or another process holds the
/// lock). A preview root with an `import.json` is adopted (T60); one whose
/// `import.json` does not read stops the run (the next start tries again); one
/// without is recorded and left alone. 2.0 data that 1.x set aside is taken back
/// before either (BK-D5).
pub fn run_if_needed(
    root: &Path,
    preview_root: Option<&Path>,
    now: SystemTime,
) -> Result<Option<MigrationReport>, MigrationError> {
    run_with(root, preview_root, now, &no_hook)
}

fn run_with(
    root: &Path,
    preview_root: Option<&Path>,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<Option<MigrationReport>, MigrationError> {
    let early = |message: String| MigrationError {
        message,
        backup_dir: None,
    };
    note_backup(None);
    let config = config_dir(root);
    // 1.x stopped halfway through going back. The marker may still be here, but
    // part of the data has moved, so this comes before anything is judged. No
    // lock is held: the run moves everything in the root, the lock file too.
    if let Some(choice) = crate::going_back::unfinished(root) {
        tracing::info!(?choice, "finishing the going back that 1.x did not");
        crate::going_back::apply(root, &config, choice, now).map_err(early)?;
    }
    let marker_path = root.join(MARKER_FILE);
    if exists(&marker_path).map_err(early)? {
        adopt::remove_leftover_journal(root);
        return Ok(None);
    }
    // A committed adoption is finished from its own plan: its source is not
    // read again, so nothing there can keep it from finishing.
    let committed = adopt::committed(root).map_err(early)?;
    let adoptable = if committed {
        None
    } else {
        find_donor(root, preview_root).map_err(early)?
    };
    let shown_preview = preview_root.map(|path| path.display().to_string());
    let has_1x = !present_1x_files(&config).map_err(early)?.is_empty();
    if !has_1x && adoptable.is_none() && !committed {
        let marker = new_marker(Outcome::Fresh, now, None, shown_preview);
        fs::create_dir_all(root).map_err(|e| early(named(root, e)))?;
        write_marker(root, &marker_path, &marker, hook).map_err(early)?;
        return Ok(Some(MigrationReport {
            marker_path,
            marker,
        }));
    }

    fs::create_dir_all(root).map_err(|e| early(named(root, e)))?;
    let Some(_lock) = try_lock(root).map_err(early)? else {
        tracing::info!("another OxiTide process is moving the data; left to it");
        return Ok(None);
    };
    if exists(&marker_path).map_err(early)? {
        return Ok(None);
    }
    adopt::remove_stale_partial(root).map_err(early)?;
    // A run that stopped while applying an adoption: finish that plan, which
    // no longer needs the preview root.
    if adopt::committed(root).map_err(early)? {
        return adopt::resume(root, now, hook).map(Some);
    }
    // The 1.x side, when there is one: backed up and checked first (M7-D1).
    let backup = if has_1x {
        let chosen = choose_backup(root, &config, now, hook).map_err(early)?;
        note_backup(Some(&chosen.0));
        Some(chosen)
    } else {
        None
    };
    let failed = |message: String| MigrationError {
        message,
        backup_dir: backup.as_ref().map(|(dir, _)| dir.clone()),
    };

    if let Some(donor) = &adoptable {
        let report = adopt::adopt(
            root,
            backup
                .as_ref()
                .map(|(dir, manifest)| (dir.as_path(), manifest)),
            donor,
            now,
            hook,
        )
        .map_err(failed)?;
        return Ok(Some(report));
    }

    let Some((backup, manifest)) = &backup else {
        return Err(early("no 1.x data to migrate".to_string()));
    };
    if let Some(preview) = &shown_preview {
        tracing::info!(
            preview = %preview,
            "a preview data root without an import marker is left alone; the 1.x data is migrated in place"
        );
    }
    let moved = migrate_in_place(root, &config, backup, manifest, hook).map_err(failed)?;
    hook(&Step::BeforeMarker).map_err(|e| failed(e.to_string()))?;
    let mut marker = new_marker(
        Outcome::Migrated,
        now,
        Some(backup.display().to_string()),
        shown_preview,
    );
    marker.files = moved.files;
    marker.kept = moved.kept;
    marker.skipped = moved.skipped;
    write_marker(root, &marker_path, &marker, hook).map_err(failed)?;
    Ok(Some(MigrationReport {
        marker_path,
        marker,
    }))
}

/// Whose data this run takes: 2.0's own, set aside by 1.x (the newest folder),
/// else the preview's.
fn find_donor(root: &Path, preview_root: Option<&Path>) -> Result<Option<adopt::Donor>, String> {
    if let Some(set_aside) = adopt::Donor::newest_set_aside(root)? {
        return Ok(Some(set_aside));
    }
    match preview_root {
        Some(path) => adopt::Donor::preview(path),
        None => Ok(None),
    }
}

fn new_marker(
    outcome: Outcome,
    now: SystemTime,
    backup_dir: Option<String>,
    preview_root: Option<String>,
) -> Marker {
    Marker {
        version: MARKER_VERSION,
        outcome,
        at: rfc3339_utc(now),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        backup_dir,
        since: None,
        preview_root,
        set_aside: None,
        plays_added: 0,
        files: Vec::new(),
        kept: Vec::new(),
        skipped: Vec::new(),
        dismissed_at: None,
    }
}

fn write_marker(root: &Path, path: &Path, marker: &Marker, hook: Hook<'_>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(marker).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes, hook, &relative(root, path))
}

/// The inventory's files present in the config folder (relative paths).
fn present_1x_files(config: &Path) -> Result<Vec<&'static str>, String> {
    let mut found = Vec::new();
    for name in MIGRATED
        .iter()
        .map(|(name, _)| *name)
        .chain(KEPT.iter().copied())
    {
        let path = under(config, name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => found.push(name),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(named(&path, e)),
        }
    }
    Ok(found)
}

// ---- The backup ----------------------------------------------------------

/// A complete backup the root still matches, or a new one.
fn choose_backup(
    root: &Path,
    config: &Path,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<(PathBuf, Manifest), String> {
    remove_stale_partials(root);
    for dir in complete_backups(root)? {
        match verify_backup(&dir) {
            Ok(manifest) => {
                if consistent(config, &dir, &manifest)? {
                    tracing::info!(backup = %dir.display(), "reusing the complete 1.x backup");
                    return Ok((dir, manifest));
                }
                tracing::info!(
                    backup = %dir.display(),
                    "the data changed since this backup; taking a new one"
                );
            }
            Err(e) => tracing::warn!(backup = %dir.display(), "backup does not verify: {e}"),
        }
    }
    let (dir, manifest) = new_backup(root, config, now, hook)?;
    if !consistent(config, &dir, &manifest)? {
        return Err("the data changed while it was being backed up".to_string());
    }
    Ok((dir, manifest))
}

/// A `.partial` folder is a copy that never completed (the process stopped);
/// the root still has every file it holds. Run under the lock, so no other run
/// is building it.
fn remove_stale_partials(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_suffix(PARTIAL_SUFFIX) else {
            continue;
        };
        if parse_backup_name(stem).is_none() || !entry.path().is_dir() {
            continue;
        }
        if let Err(e) = fs::remove_dir_all(entry.path()) {
            tracing::warn!("could not remove the incomplete backup {name}: {e}");
        }
    }
}

/// `config.v1-backup-<YYYY-MM-DD>[-<n>]` → (date, n), `n` = 1 without a suffix.
fn parse_backup_name(name: &str) -> Option<(String, u32)> {
    parse_dated_name(name, BACKUP_PREFIX)
}

/// `<prefix><YYYY-MM-DD>[-<n>]` → (date, n).
pub(crate) fn parse_dated_name(name: &str, prefix: &str) -> Option<(String, u32)> {
    let rest = name.strip_prefix(prefix)?;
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

/// Complete backup folders (renamed, with a manifest), oldest first.
fn complete_backups(root: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(named(root, e)),
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(key) = name.to_str().and_then(parse_backup_name) else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() && path.join(MANIFEST_FILE).is_file() {
            found.push((key, path));
        }
    }
    found.sort();
    Ok(found.into_iter().map(|(_, path)| path).collect())
}

fn utc_date(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

fn free_backup_name(root: &Path, date: &str) -> Result<String, String> {
    for n in 1..=999u32 {
        let name = if n == 1 {
            format!("{BACKUP_PREFIX}{date}")
        } else {
            format!("{BACKUP_PREFIX}{date}-{n}")
        };
        let partial = root.join(format!("{name}{PARTIAL_SUFFIX}"));
        if !exists(&root.join(&name))? && !exists(&partial)? {
            return Ok(name);
        }
    }
    Err("no free backup folder name".to_string())
}

/// Copy, check, rename. A failure removes the partial copy (it holds copies
/// only) and leaves the root as it was.
fn new_backup(
    root: &Path,
    config: &Path,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<(PathBuf, Manifest), String> {
    let name = free_backup_name(root, &utc_date(now))?;
    let dir = root.join(&name);
    let partial = root.join(format!("{name}{PARTIAL_SUFFIX}"));
    fs::create_dir(&partial).map_err(|e| named(&partial, e))?;
    let manifest = match build_backup(config, &partial, now, hook) {
        Ok(manifest) => manifest,
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            return Err(format!("the 1.x backup failed: {e}"));
        }
    };
    if let Err(e) = rename_retrying(&partial, &dir) {
        let _ = fs::remove_dir_all(&partial);
        return Err(format!("the 1.x backup failed: {}", named(&dir, e)));
    }
    sync_dir(root);
    tracing::info!(backup = %dir.display(), files = manifest.files.len(), "1.x data backed up");
    hook(&Step::BackupComplete).map_err(|e| e.to_string())?;
    Ok((dir, manifest))
}

fn build_backup(
    config: &Path,
    partial: &Path,
    now: SystemTime,
    hook: Hook<'_>,
) -> Result<Manifest, String> {
    let mut files = Vec::new();
    let mut excluded = 0u64;
    copy_tree(config, partial, &mut files, &mut excluded, hook)?;
    if files.iter().any(|entry| entry.path == MANIFEST_FILE) {
        return Err(format!("the config folder holds a {MANIFEST_FILE}"));
    }
    hook(&Step::BackupCopied).map_err(|e| e.to_string())?;
    let manifest = Manifest {
        version: MANIFEST_VERSION,
        created_at: rfc3339_utc(now),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        from: config.display().to_string(),
        files,
        excluded,
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let path = partial.join(MANIFEST_FILE);
    write_new_synced(&path, &bytes).map_err(|e| named(&path, e))?;
    hook(&Step::ManifestWritten).map_err(|e| e.to_string())?;
    // Read back from disk: the manifest as written, then every copy against it.
    let read_back = verify_backup(partial)?;
    if read_back != manifest {
        return Err("the manifest did not read back as written".to_string());
    }
    Ok(manifest)
}

/// What the backup leaves out, by the entry's path in the config folder.
fn excluded(components: &[&str], is_dir: bool) -> bool {
    let name = components.last().copied().unwrap_or_default();
    // The app's own run files and backups (the config folder is the data root
    // on Linux): the marker, the lock and the adoption journal are all
    // `migration.*`. The 2.0 data 1.x set aside, and its journal: not 1.x's, and
    // kept where they are. And the logs, which are not data and which this
    // process is writing (Windows keeps them outside the config folder).
    let run_file = matches!(components, [top] if top.starts_with(BACKUP_PREFIX)
        || top.starts_with(RUN_FILE_PREFIX)
        || top.starts_with(crate::going_back::SET_ASIDE_PREFIX)
        || top.starts_with(crate::going_back::JOURNAL_PREFIX)
        || (*top == "logs" && is_dir));
    // Local covers' thumbnails (2.0, disposable), present only when a failed
    // run let the app start.
    let thumbnails = is_dir && components == ["cache", "art"];
    // The audio cache, wherever `[cache] dir` put it.
    run_file || thumbnails || (!is_dir && is_audio_cache_file(name))
}

/// `oxitide-audio`'s cache files (1.x `cache.rs`): committed entries, their
/// sidecars, downloads in flight and the write probe.
fn is_audio_cache_file(name: &str) -> bool {
    name.ends_with(".fmp4")
        || name.ends_with(".fmp4.meta")
        || name.ends_with(".part")
        || name.starts_with(".oxitide-probe-")
}

fn copy_tree(
    from: &Path,
    to: &Path,
    files: &mut Vec<ManifestEntry>,
    excluded_count: &mut u64,
    hook: Hook<'_>,
) -> Result<(), String> {
    let mut stack: Vec<Vec<String>> = vec![Vec::new()];
    while let Some(prefix) = stack.pop() {
        let dir = prefix.iter().fold(from.to_path_buf(), |p, c| p.join(c));
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| named(&dir, e))?
            .collect::<Result<_, _>>()
            .map_err(|e| named(&dir, e))?;
        entries.sort_by_key(|entry| entry.file_name());
        // Directories after the files, in name order (popped in reverse).
        let mut dirs = Vec::new();
        for entry in entries {
            let source = entry.path();
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| format!("{}: a name that is not UTF-8", source.display()))?;
            let meta = fs::symlink_metadata(&source).map_err(|e| named(&source, e))?;
            let mut components: Vec<&str> = prefix.iter().map(String::as_str).collect();
            components.push(&name);
            if excluded(&components, meta.is_dir()) {
                *excluded_count += 1;
                continue;
            }
            let rel = components.join("/");
            if meta.is_dir() {
                let target = under(to, &rel);
                fs::create_dir(&target).map_err(|e| named(&target, e))?;
                let mut next = prefix.clone();
                next.push(name);
                dirs.push(next);
            } else if meta.is_file() {
                let target = under(to, &rel);
                let (size, sha256) = copy_file(&source, &target)?;
                files.push(ManifestEntry {
                    path: rel.clone(),
                    size,
                    sha256,
                    mtime: meta.modified().ok().and_then(unix_millis),
                });
                hook(&Step::BackupFile(rel)).map_err(|e| e.to_string())?;
            } else {
                // A link or anything else that is not a plain file: not data
                // the app wrote.
                tracing::warn!(entry = %rel, "not a file or folder; left out of the backup");
                *excluded_count += 1;
            }
        }
        stack.extend(dirs.into_iter().rev());
    }
    Ok(())
}

/// Copy one file, hashing what was read; the copy is synced.
fn copy_file(source: &Path, target: &Path) -> Result<(u64, String), String> {
    let mut input = File::open(source).map_err(|e| named(source, e))?;
    let mut output = File::create_new(target).map_err(|e| named(target, e))?;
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

/// Read a backup's manifest and check every file it lists against it.
pub(crate) fn verify_backup(dir: &Path) -> Result<Manifest, String> {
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
        let file = under(dir, &entry.path);
        let (size, sha256) = hash_file(&file)?;
        if size != entry.size || sha256 != entry.sha256 {
            return Err(format!("{} does not match the manifest", entry.path));
        }
    }
    Ok(manifest)
}

fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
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

fn unix_millis(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// Whether the root still holds what `backup` holds, for every file a run
/// writes: absent in both, the same bytes, or (for a file that reads) the same
/// data through its reader, which is what a migrated file holds. Anything else
/// means the root changed after the backup (a failed run let the app start and
/// write), so writing the backup's files would undo that.
fn consistent(config: &Path, backup: &Path, manifest: &Manifest) -> Result<bool, String> {
    for (name, kind) in MIGRATED {
        let entry = manifest.files.iter().find(|entry| entry.path == *name);
        let live_path = under(config, name);
        let live = read_optional(&live_path)?;
        let (entry, live) = match (entry, live) {
            (None, None) => continue,
            (Some(entry), Some(live)) => (entry, live),
            _ => return Ok(false),
        };
        let saved_path = under(backup, name);
        let saved = fs::read(&saved_path).map_err(|e| named(&saved_path, e))?;
        let same = match decode(*kind, &saved) {
            // Left as it was by a run: still the same bytes.
            Err(_) => hex(&Sha256::digest(&live)) == entry.sha256,
            Ok(saved) => decode(*kind, &live).is_ok_and(|live| live.data == saved.data),
        };
        if !same {
            return Ok(false);
        }
    }
    // Kept as they are in place, but read from the backup by an adoption.
    for name in ADOPTION_READS {
        let entry = manifest.files.iter().find(|entry| entry.path == *name);
        let live = read_optional(&under(config, name))?;
        let same = match (entry, live) {
            (None, None) => true,
            (Some(entry), Some(live)) => hex(&Sha256::digest(&live)) == entry.sha256,
            _ => false,
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

// ---- The in-place migration ------------------------------------------------

#[derive(Debug, Default)]
struct Moved {
    files: Vec<String>,
    kept: Vec<String>,
    skipped: Vec<SkippedFile>,
}

/// Read every migrated file from the backup and write it into the root.
fn migrate_in_place(
    root: &Path,
    config: &Path,
    backup: &Path,
    manifest: &Manifest,
    hook: Hook<'_>,
) -> Result<Moved, String> {
    let mut moved = Moved::default();
    for (name, kind) in MIGRATED {
        let Some(entry) = manifest.files.iter().find(|entry| entry.path == *name) else {
            continue;
        };
        let saved_path = under(backup, name);
        let saved = fs::read(&saved_path).map_err(|e| named(&saved_path, e))?;
        if hex(&Sha256::digest(&saved)) != entry.sha256 {
            return Err(format!("the backup's {name} changed since it was checked"));
        }
        let live = under(config, name);
        let shown = relative(root, &live);
        match decode(*kind, &saved) {
            Ok(decoded) => {
                write_atomic(&live, &decoded.bytes, hook, &shown)?;
                moved.files.push(shown.clone());
                hook(&Step::Migrated(shown)).map_err(|e| e.to_string())?;
            }
            Err(reason) => {
                tracing::warn!(file = %shown, %reason, "left as it was");
                moved.skipped.push(SkippedFile {
                    file: shown,
                    reason,
                });
            }
        }
    }
    for name in KEPT {
        if manifest.files.iter().any(|entry| entry.path == *name) {
            moved.kept.push(relative(root, &under(config, name)));
        }
    }
    Ok(moved)
}

/// A file read by its module's reader: what the module's writer writes for it,
/// and its data for comparison.
struct Decoded {
    bytes: Vec<u8>,
    data: serde_json::Value,
}

/// The module's tolerant reader, then its 2.0 writer. The error is a fixed
/// reason, never the file's text or a parser message quoting it.
fn decode(kind: Kind, bytes: &[u8]) -> Result<Decoded, String> {
    const UNREADABLE: &str = "did not read";
    const UNWRITABLE: &str = "could not be written in the 2.0 form";
    fn unreadable<E>(_: E) -> String {
        UNREADABLE.to_string()
    }
    fn unwritable<E>(_: E) -> String {
        UNWRITABLE.to_string()
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
    let (text, data) = match kind {
        Kind::Config => {
            let config = crate::config::Config::parse(text).map_err(unreadable)?;
            (
                config.to_toml().map_err(unwritable)?,
                serde_json::to_value(&config),
            )
        }
        Kind::Session => {
            let session = crate::session::parse(text).map_err(|error| match error {
                crate::session::SessionReadError::Unsupported(version) => {
                    format!("unsupported version {version}")
                }
                crate::session::SessionReadError::Malformed(_) => UNREADABLE.to_string(),
            })?;
            (
                crate::session::encode(&session).map_err(unwritable)?,
                serde_json::to_value(&session),
            )
        }
        Kind::History => {
            let records = crate::history::parse_file(text)?;
            (
                crate::history::encode_file(&records).map_err(unwritable)?,
                serde_json::to_value(&records),
            )
        }
        Kind::TrackFlags => {
            let cache = crate::track_flags::parse_file(text).map_err(unreadable)?;
            (
                crate::track_flags::encode_file(&cache).map_err(unwritable)?,
                serde_json::to_value(&cache),
            )
        }
        Kind::Lyrics => {
            let cache = crate::lyrics::parse_file(text).map_err(unreadable)?;
            (
                crate::lyrics::encode_file(&cache).map_err(unwritable)?,
                serde_json::to_value(&cache),
            )
        }
        Kind::Palettes => {
            let cache = crate::artwork::parse_file(text).map_err(unreadable)?;
            (
                crate::artwork::encode_file(cache.palettes()).map_err(unwritable)?,
                serde_json::to_value(&cache),
            )
        }
    };
    Ok(Decoded {
        bytes: text.into_bytes(),
        data: data.map_err(unreadable)?,
    })
}

// ---- Files -----------------------------------------------------------------

/// `base` joined with a `/`-separated relative path.
fn under(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

fn named(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

fn exists(path: &Path) -> Result<bool, String> {
    path.try_exists().map_err(|e| named(path, e))
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(named(path, e)),
    }
}

fn write_new_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `<name>.migrate.tmp`, written and synced, then renamed over the file: a
/// reader (or a crash) sees the old file or the new one, never a part. Not the
/// modules' `<name>.tmp`, so a leftover of a crashed 1.x write is not taken
/// over (it stays, and is in the backup).
fn write_atomic(path: &Path, bytes: &[u8], hook: Hook<'_>, shown: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| named(parent, e))?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(TMP_SUFFIX);
    let tmp = path.with_file_name(name);
    let written = File::create(&tmp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(named(&tmp, e));
    }
    if let Err(e) = hook(&Step::TempWritten(shown.to_string())) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    if let Err(e) = rename_retrying(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(named(path, e));
    }
    sync_dir(parent);
    Ok(())
}

/// A rename Windows can refuse for a moment after the files were written (a
/// virus scanner holding one open): a few tries, under a second in all.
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

/// The run's lock, or `None` when another process holds it. The file is left
/// in place (empty); the OS releases the lock when the handle closes.
fn try_lock(root: &Path) -> Result<Option<File>, String> {
    let path = root.join(LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| named(&path, e))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(named(&path, e)),
    }
}

// ---- Startup and the notice ------------------------------------------------

/// A run that stopped in this process, for the notice. Kept in memory only:
/// `migration.json` would say the run is done, and the next start tries again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    backup_dir: Option<String>,
}

static FAILURE: Mutex<Option<Failure>> = Mutex::new(None);

thread_local! {
    /// The complete backup the run on this thread is using, so a `failed`
    /// notice after a caught panic can still name it.
    static RUN_BACKUP: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn note_backup(dir: Option<&Path>) {
    RUN_BACKUP.with(|cell| *cell.borrow_mut() = dir.map(Path::to_path_buf));
}

fn noted_backup() -> Option<PathBuf> {
    RUN_BACKUP.with(|cell| cell.borrow().clone())
}

/// Called before anything reads `config.toml`, in the release identity only
/// (`!IMPORTS_RELEASE_DATA`). A failure (or a panic) is logged and kept for the
/// notice; it never blocks startup: the app runs on the 1.x files as they are,
/// which every module reads tolerantly.
pub fn run_at_startup() {
    // A perf run's own data root holds no 1.x data, and takes over no preview's.
    if crate::perf::data_root().is_some() {
        return;
    }
    let failure = startup(
        crate::identity::IMPORTS_RELEASE_DATA,
        startup_roots,
        SystemTime::now(),
    );
    *FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = failure;
}

/// The release root and, when a preview build has run (its `import.json`
/// exists), the preview root.
fn startup_roots() -> Option<(PathBuf, Option<PathBuf>)> {
    let root = crate::config::data_root()?;
    let preview = crate::config::preview_data_root()
        .filter(|path| path.join(crate::import::MARKER_FILE).is_file());
    Some((root, preview))
}

fn startup(
    imports_release_data: bool,
    roots: impl FnOnce() -> Option<(PathBuf, Option<PathBuf>)>,
    now: SystemTime,
) -> Option<Failure> {
    startup_with(imports_release_data, roots, |root, preview| {
        run_if_needed(root, preview, now)
    })
}

/// `startup` with the run as a parameter, for the tests' step hook.
fn startup_with(
    imports_release_data: bool,
    roots: impl FnOnce() -> Option<(PathBuf, Option<PathBuf>)>,
    run: impl FnOnce(&Path, Option<&Path>) -> Result<Option<MigrationReport>, MigrationError>,
) -> Option<Failure> {
    // A preview build imports a copy instead (`import.rs`) and never runs this.
    if imports_release_data {
        return None;
    }
    let Some((root, preview)) = roots() else {
        tracing::warn!("first-run migration skipped: no data root available");
        return None;
    };
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(&root, preview.as_deref())
    }));
    if run.is_err() {
        // The app goes on in this process: never on a half-adopted root.
        let recovered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            adopt::recover_after_panic(&root)
        }));
        if recovered.is_err() {
            tracing::error!("undoing the interrupted first run panicked too");
        }
    }
    match run {
        Ok(Ok(Some(report))) => {
            let marker = &report.marker;
            tracing::info!(
                outcome = ?marker.outcome,
                files = marker.files.len(),
                kept = marker.kept.len(),
                skipped = marker.skipped.len(),
                backup = marker.backup_dir.as_deref().unwrap_or("none"),
                preview_left = marker.preview_root.is_some() && marker.outcome != Outcome::Adopted,
                set_aside = marker.set_aside.as_deref().unwrap_or("none"),
                plays_added = marker.plays_added,
                "first run done"
            );
            None
        }
        Ok(Ok(None)) => None,
        Ok(Err(error)) => {
            tracing::warn!(
                "first-run migration stopped, running on the 1.x files as they are: {error}"
            );
            Some(Failure {
                backup_dir: error.backup_dir.map(|dir| dir.display().to_string()),
            })
        }
        Err(_) => {
            tracing::warn!("first-run migration panicked; running on the 1.x files as they are");
            Some(Failure {
                backup_dir: noted_backup().map(|dir| dir.display().to_string()),
            })
        }
    }
}

/// `get_migration_notice`'s outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeOutcome {
    Adopted,
    TakenBack,
    Migrated,
    Failed,
}

/// The one-time notice (M7-D7; plan "The notice's shapes").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MigrationNoticeDto {
    pub outcome: NoticeOutcome,
    /// The backup folder's full path; absent only when `failed` happened before
    /// the backup completed.
    pub backup_dir: Option<String>,
    /// RFC 3339 UTC. `adopted`: the preview's `imported_at`. `taken_back`: when
    /// 2.0 last wrote the data that is back.
    pub since: Option<String>,
    /// The plays made in 1.x that were added (`taken_back` only, else 0).
    pub plays_added: u64,
    /// Files left as they were, relative to the data root with `/`.
    pub skipped: Vec<String>,
}

/// What the notice says now, or `None` when there is nothing to say.
pub fn notice() -> Option<MigrationNoticeDto> {
    let failure = FAILURE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    notice_for(failure.as_ref(), crate::config::data_root().as_deref())
}

fn notice_for(failure: Option<&Failure>, root: Option<&Path>) -> Option<MigrationNoticeDto> {
    if let Some(failure) = failure {
        return Some(MigrationNoticeDto {
            outcome: NoticeOutcome::Failed,
            backup_dir: failure.backup_dir.clone(),
            since: None,
            plays_added: 0,
            skipped: Vec::new(),
        });
    }
    let marker = match read_marker(&root?.join(MARKER_FILE)) {
        Ok(marker) => marker?,
        Err(e) => {
            tracing::warn!("{MARKER_FILE} did not read: {e}");
            return None;
        }
    };
    if marker.dismissed_at.is_some() {
        return None;
    }
    let outcome = match marker.outcome {
        Outcome::Fresh => return None,
        Outcome::Migrated => NoticeOutcome::Migrated,
        Outcome::Adopted => NoticeOutcome::Adopted,
        Outcome::TakenBack => NoticeOutcome::TakenBack,
    };
    Some(MigrationNoticeDto {
        outcome,
        backup_dir: marker.backup_dir,
        // Only an adoption writes them.
        since: marker.since,
        plays_added: marker.plays_added,
        skipped: marker.skipped.into_iter().map(|file| file.file).collect(),
    })
}

/// Dismiss the notice. A failure is forgotten for this start only (the next
/// start tries again); a finished run's dismissal is stored in
/// `migration.json`.
pub fn dismiss_notice(now: SystemTime) -> Result<(), String> {
    let failure = FAILURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if failure.is_some() {
        return Ok(());
    }
    match crate::config::data_root() {
        Some(root) => dismiss_at(&root, now),
        None => Ok(()),
    }
}

fn dismiss_at(root: &Path, now: SystemTime) -> Result<(), String> {
    let path = root.join(MARKER_FILE);
    let Some(mut marker) = read_marker(&path)? else {
        return Ok(());
    };
    if marker.dismissed_at.is_some() {
        return Ok(());
    }
    marker.dismissed_at = Some(rfc3339_utc(now));
    write_marker(root, &path, &marker, &no_hook)
}

fn read_marker(path: &Path) -> Result<Option<Marker>, String> {
    let Some(bytes) = read_optional(path)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| format!("{MARKER_FILE} did not read"))
}

#[cfg(test)]
mod tests;
