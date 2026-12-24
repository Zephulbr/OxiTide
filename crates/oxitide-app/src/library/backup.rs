//! Backup sets (V2-D31): one folder `backups/<UTC timestamp>-<reason>/` per set.
//!
//! A set holds a `VACUUM INTO` copy of `library.db`, the protected state files
//! that exist, and a `manifest.json` with each file's size and SHA-256. The copy
//! is checked with `quick_check` as the copy, not only the source. The set is
//! built in `<name>.partial/` and renamed when complete; a set that fails is
//! removed, so no half-written set is ever listed or restored.
//!
//! Retention keeps the 7 newest daily sets and the 5 newest pre-operation sets. A set
//! the user made (`manual`, BK-D13) counts towards neither and stays until they delete it.
//! Only a set whose name, manifest and library copy all read is ever deleted:
//! an unreadable or damaged set is kept and does not count towards the quotas.
//! Because the newest good set of each kind is always among the survivors, the
//! last good copy is never the one deleted. While a degraded marker stands, a
//! set created before its `since` is kept as well and does not count towards the
//! quotas, and an unreadable marker keeps every set (see `library/mod.rs`).

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_local::db::rusqlite::{self, Connection, ErrorCode, OpenFlags};
use oxitide_local::db::{self};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ops_lock, refuse_on_async_runtime, with_suffix, Error, Layout, ProtectedFile};

/// The copy of `library.db` inside a set.
pub(super) const LIBRARY_FILE: &str = "library.db";
/// The manifest inside a set.
pub(crate) const MANIFEST_FILE: &str = "manifest.json";
const MANIFEST_VERSION: u32 = 1;
/// A set's name starts with its UTC stamp, `YYYYMMDDTHHMMSSZ`.
const STAMP_LEN: usize = 16;
/// `rfc3339` writes `YYYY-MM-DDTHH:MM:SSZ`.
const RFC3339_LEN: usize = 20;
/// A daily set is due once the newest one is this old (V2-D31).
const DAILY_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Retention (V2-D31): how many of each kind survive, newest first.
pub(super) const DAILY_KEPT: usize = 7;
pub(super) const PRE_OPERATION_KEPT: usize = 5;

/// Why a set was taken. `Daily` is the rolling set and `Manual` one the user made with
/// *Back up now*; every other reason is taken just before one operation and counts
/// towards the pre-operation quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Daily,
    Migration,
    ForgetMissing,
    M3uImport,
    Restore,
    PlaylistDelete,
    CarryOver,
    Migration1x,
    SourceRemove,
    Manual,
}

impl Reason {
    const ALL: [Reason; 10] = [
        Reason::Daily,
        Reason::Migration,
        Reason::ForgetMissing,
        Reason::M3uImport,
        Reason::Restore,
        Reason::PlaylistDelete,
        Reason::CarryOver,
        Reason::Migration1x,
        Reason::SourceRemove,
        Reason::Manual,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Daily => "daily",
            Reason::Migration => "migration",
            Reason::ForgetMissing => "forget-missing",
            Reason::M3uImport => "m3u-import",
            Reason::Restore => "restore",
            Reason::PlaylistDelete => "playlist-delete",
            Reason::CarryOver => "carry-over",
            Reason::Migration1x => "migration-1x",
            Reason::SourceRemove => "source-remove",
            Reason::Manual => "manual",
        }
    }
}

/// What the operation a set was taken for was about (BK-D10): the playlist about to be
/// deleted. Absent for every other reason, and in sets written before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    pub id: String,
    pub name: String,
}

/// Row counts of the three tables, as the manifest records them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub favorites: u64,
    pub playlists: u64,
    pub playlist_entries: u64,
}

/// One file inside a set, as the manifest records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

/// `manifest.json`: what the set holds and what it was taken for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub app_version: String,
    /// The schema version of the copied `library.db`.
    pub schema_version: u32,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Subject>,
    /// RFC 3339, UTC.
    pub created_at: String,
    pub counts: Counts,
    pub files: Vec<FileEntry>,
}

/// One backup set as listed: what its name says and what its manifest says.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupSet {
    pub name: String,
    pub path: PathBuf,
    /// From the name; `None` when the name does not read as a set.
    pub reason: Option<Reason>,
    /// From the name, to the second; `None` when the name does not read.
    pub created_at: Option<SystemTime>,
    /// `None` when the manifest is missing or does not parse.
    pub manifest: Option<Manifest>,
}

/// `YYYYMMDDTHHMMSSZ`: UTC, sortable as text, and legal in a Windows file name.
pub(super) fn stamp(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = civil(time);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// RFC 3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`), the form of the manifest's `created_at`.
pub(super) fn rfc3339(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = civil(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil(time: SystemTime) -> (i64, u32, u32, u32, u32, u32) {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    });
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    (
        year,
        month,
        day,
        u32::try_from(rest / 3_600).unwrap_or(0),
        u32::try_from(rest % 3_600 / 60).unwrap_or(0),
        u32::try_from(rest % 60).unwrap_or(0),
    )
}

/// Howard Hinnant's `civil_from_days`: a proleptic Gregorian date from a day
/// count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400;
    (
        if month <= 2 { year + 1 } else { year },
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

/// The inverse of [`civil_from_days`]: days since 1970-01-01 of a proleptic
/// Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Reads a `YYYYMMDDTHHMMSSZ` stamp back to a time, or `None` for anything else.
fn parse_stamp(text: &str) -> Option<SystemTime> {
    if text.len() != STAMP_LEN
        || !text.is_ascii()
        || text.get(8..9)? != "T"
        || text.get(15..16)? != "Z"
    {
        return None;
    }
    time_of(
        digits(text, 0..4)?,
        digits(text, 4..6)?,
        digits(text, 6..8)?,
        digits(text, 9..11)?,
        digits(text, 11..13)?,
        digits(text, 13..15)?,
    )
}

/// Reads the RFC 3339 form `rfc3339` writes (`YYYY-MM-DDTHH:MM:SSZ`), or `None`.
/// The marker's `since` is read this way.
pub(super) fn parse_rfc3339(text: &str) -> Option<SystemTime> {
    if text.len() != RFC3339_LEN || !text.is_ascii() {
        return None;
    }
    let separators = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'Z'),
    ];
    if separators
        .iter()
        .any(|&(at, expected)| text.as_bytes()[at] != expected)
    {
        return None;
    }
    time_of(
        digits(text, 0..4)?,
        digits(text, 5..7)?,
        digits(text, 8..10)?,
        digits(text, 11..13)?,
        digits(text, 14..16)?,
        digits(text, 17..19)?,
    )
}

/// The digits of `text` in `range` as a number, or `None` when any byte is not a digit.
fn digits(text: &str, range: std::ops::Range<usize>) -> Option<i64> {
    let part = text.get(range)?;
    if part.bytes().all(|byte| byte.is_ascii_digit()) {
        part.parse().ok()
    } else {
        None
    }
}

/// The UTC time of a calendar date and clock reading, or `None` out of range.
fn time_of(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Option<SystemTime> {
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    u64::try_from(seconds)
        .ok()
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
}

/// `<stamp>-<reason>`, or `<stamp>-<reason>-<n>` for a second set taken in the
/// same second. `None` for any other name.
pub(super) fn parse_set_name(name: &str) -> Option<(SystemTime, Reason)> {
    let time = parse_stamp(name.get(..STAMP_LEN)?)?;
    let rest = name.get(STAMP_LEN..)?.strip_prefix('-')?;
    let reason = Reason::ALL.into_iter().find(|reason| {
        let kind = reason.as_str();
        rest == kind
            || rest
                .strip_prefix(kind)
                .and_then(|tail| tail.strip_prefix('-'))
                .is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                })
    })?;
    Some((time, reason))
}

/// Opens a database read-only. Nothing this module does on a copy or a
/// readable file writes to it.
pub(super) fn open_read_only(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(db::BUSY_TIMEOUT)?;
    Ok(connection)
}

/// `PRAGMA quick_check`: `None` when the file passes, the first problem otherwise.
pub(super) fn quick_check(connection: &Connection) -> rusqlite::Result<Option<String>> {
    let first: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    Ok((first != "ok").then_some(first))
}

/// A SQLite error that means the file itself is damaged, as opposed to a lock or
/// a permission problem that renaming the file would not fix.
pub(super) fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

/// Whether this file's playlists can be in Recently deleted (schema 3, BK-D18). A copy in
/// an older set has no such column: every playlist in it is a live one.
pub(super) fn has_deleted_at(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('playlists') WHERE name = 'deleted_at')",
        [],
        |row| row.get(0),
    )
}

/// The row counts of the three tables, which all exist from schema v1. A playlist in
/// Recently deleted counts neither itself nor its entries.
pub(super) fn counts_of(connection: &Connection) -> rusqlite::Result<Counts> {
    let rows = |query: &str| -> rusqlite::Result<u64> {
        let count: i64 = connection.query_row(query, [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    };
    let (playlists, entries) = if has_deleted_at(connection)? {
        (
            "SELECT COUNT(*) FROM playlists WHERE deleted_at IS NULL",
            "SELECT COUNT(*) FROM playlist_entries e
             JOIN playlists p ON p.id = e.playlist_id WHERE p.deleted_at IS NULL",
        )
    } else {
        (
            "SELECT COUNT(*) FROM playlists",
            "SELECT COUNT(*) FROM playlist_entries",
        )
    };
    Ok(Counts {
        favorites: rows("SELECT COUNT(*) FROM favorites")?,
        playlists: rows(playlists)?,
        playlist_entries: rows(entries)?,
    })
}

/// What a database copy says about itself once it has passed `quick_check`.
pub(super) struct Checked {
    pub schema_version: u32,
    pub counts: Counts,
}

/// Runs `quick_check` on a copy and reads what the manifest will record.
pub(super) fn check_copy(path: &Path) -> Result<Checked, Error> {
    let connection = open_read_only(path).map_err(|source| Error::sqlite(path, source))?;
    if let Some(reason) = quick_check(&connection).map_err(|source| Error::sqlite(path, source))? {
        return Err(Error::Damaged {
            path: path.to_path_buf(),
            reason,
        });
    }
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|source| Error::sqlite(path, source))?;
    let schema_version = u32::try_from(version).map_err(|_| Error::Damaged {
        path: path.to_path_buf(),
        reason: format!("schema version {version}"),
    })?;
    let counts = counts_of(&connection).map_err(|source| Error::sqlite(path, source))?;
    Ok(Checked {
        schema_version,
        counts,
    })
}

/// `VACUUM INTO` from a read-only connection: a consistent snapshot, taken while
/// the writer keeps going.
fn vacuum_into(source: &Path, destination: &Path) -> Result<(), Error> {
    let target = destination.to_str().ok_or_else(|| {
        Error::io(
            destination,
            io::Error::new(io::ErrorKind::InvalidInput, "the copy's path is not UTF-8"),
        )
    })?;
    let connection = open_read_only(source).map_err(|error| Error::sqlite(source, error))?;
    connection
        .execute("VACUUM INTO ?1", [target])
        .map_err(|error| Error::sqlite(source, error))?;
    Ok(())
}

/// Makes sure the copy is one self-contained file (rollback journal, no `-wal`),
/// so a restore never needs a sidecar for it.
fn to_delete_mode(path: &Path) -> Result<(), Error> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|source| Error::sqlite(path, source))?;
    let mode: String = connection
        .pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))
        .map_err(|source| Error::sqlite(path, source))?;
    if mode.eq_ignore_ascii_case("delete") {
        Ok(())
    } else {
        Err(Error::Damaged {
            path: path.to_path_buf(),
            reason: format!("journal mode {mode}"),
        })
    }
}

/// Creates `path` (never over an existing file), writes `bytes` and syncs them.
pub(super) fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|source| Error::io(path, source))?;
    file.write_all(bytes)
        .map_err(|source| Error::io(path, source))?;
    file.sync_all().map_err(|source| Error::io(path, source))
}

fn sync_file(path: &Path) -> Result<(), Error> {
    OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|source| Error::io(path, source))
}

/// Copies `source` to `target` through `<target>.tmp`, and renames it into
/// place. Never replaces an existing `target`.
pub(super) fn copy_into_place(source: &Path, target: &Path) -> Result<(), Error> {
    let bytes = fs::read(source).map_err(|error| Error::io(source, error))?;
    let staged = with_suffix(target, ".tmp");
    // A leftover from an earlier copy is ours to remove; anything else fails below.
    let _ = fs::remove_file(&staged);
    write_synced(&staged, &bytes)?;
    if target.exists() {
        let _ = fs::remove_file(&staged);
        return Err(Error::io(
            target,
            io::Error::new(io::ErrorKind::AlreadyExists, "the target already exists"),
        ));
    }
    fs::rename(&staged, target).map_err(|error| {
        let _ = fs::remove_file(&staged);
        Error::io(target, error)
    })
}

/// Lower-case hex of a file's SHA-256.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn entry(name: &str, bytes: &[u8]) -> FileEntry {
    FileEntry {
        name: name.to_owned(),
        bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        sha256: sha256_hex(bytes),
    }
}

/// The bytes of a protected file, or `None` when it does not exist. A
/// JSON-lines file is copied only through its last newline: a line still being
/// appended is not part of the copy.
fn read_protected(file: &ProtectedFile) -> Result<Option<Vec<u8>>, Error> {
    match fs::read(&file.path) {
        Ok(bytes) if file.name.ends_with(".jsonl") => Ok(Some(complete_lines(&bytes).to_vec())),
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(&file.path, error)),
    }
}

fn complete_lines(bytes: &[u8]) -> &[u8] {
    match bytes.iter().rposition(|byte| *byte == b'\n') {
        Some(last) => &bytes[..=last],
        None => &[],
    }
}

/// Fills `dir` (a `.partial` folder) with the copy, the protected files and the
/// manifest. The caller removes `dir` when this fails.
fn fill_set(
    layout: &Layout,
    dir: &Path,
    reason: Reason,
    subject: Option<Subject>,
    now: SystemTime,
) -> Result<Manifest, Error> {
    let staged = dir.join("library.db.tmp");
    vacuum_into(&layout.database, &staged)?;
    to_delete_mode(&staged)?;
    let checked = check_copy(&staged)?;
    let copy = dir.join(LIBRARY_FILE);
    fs::rename(&staged, &copy).map_err(|error| Error::io(&staged, error))?;
    sync_file(&copy)?;
    let library_bytes = fs::read(&copy).map_err(|error| Error::io(&copy, error))?;
    let mut files = vec![entry(LIBRARY_FILE, &library_bytes)];
    for file in &layout.protected {
        if let Some(bytes) = read_protected(file)? {
            write_synced(&dir.join(file.name), &bytes)?;
            files.push(entry(file.name, &bytes));
        }
    }
    let manifest = Manifest {
        version: MANIFEST_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        schema_version: checked.schema_version,
        reason: reason.as_str().to_owned(),
        subject,
        created_at: rfc3339(now),
        counts: checked.counts,
        files,
    };
    write_synced(
        &dir.join(MANIFEST_FILE),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

/// Removes a folder this module made. A failure is logged, never fatal.
fn remove_dir(path: &Path) {
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(path = %path.display(), "could not remove: {error}"),
    }
}

/// `<stamp>-<reason>`, with `-2`, `-3`… when that name is taken by a set or by
/// a leftover.
fn unique_name(backups: &Path, stamp: &str, reason: Reason) -> String {
    let base = format!("{stamp}-{}", reason.as_str());
    let taken = |name: &str| {
        ["", ".partial", ".removing"]
            .iter()
            .any(|suffix| backups.join(format!("{name}{suffix}")).exists())
    };
    let mut name = base.clone();
    let mut counter = 2_u32;
    while taken(&name) {
        name = format!("{base}-{counter}");
        counter += 1;
    }
    name
}

/// Builds one set and renames it into place. The caller holds the operations
/// lock.
pub(super) fn create_set_locked(
    layout: &Layout,
    reason: Reason,
    now: SystemTime,
) -> Result<BackupSet, Error> {
    create_set_about(layout, reason, None, now)
}

/// [`create_set_locked`] for an operation on one playlist, which the manifest names.
fn create_set_about(
    layout: &Layout,
    reason: Reason,
    subject: Option<Subject>,
    now: SystemTime,
) -> Result<BackupSet, Error> {
    fs::create_dir_all(&layout.backups).map_err(|error| Error::io(&layout.backups, error))?;
    let name = unique_name(&layout.backups, &stamp(now), reason);
    let partial = layout.backups.join(format!("{name}.partial"));
    let path = layout.backups.join(&name);
    fs::create_dir(&partial).map_err(|error| Error::io(&partial, error))?;
    let manifest = match fill_set(layout, &partial, reason, subject, now) {
        Ok(manifest) => manifest,
        Err(error) => {
            remove_dir(&partial);
            tracing::warn!(set = %name, "a library backup set failed and was removed: {error}");
            return Err(error);
        }
    };
    if let Err(error) = fs::rename(&partial, &path) {
        remove_dir(&partial);
        return Err(Error::io(&path, error));
    }
    tracing::info!(set = %name, reason = reason.as_str(), "library backup set taken");
    Ok(BackupSet {
        created_at: parse_set_name(&name).map(|(time, _)| time),
        reason: Some(reason),
        manifest: Some(manifest),
        path,
        name,
    })
}

/// Reads `manifest.json` of a set folder, or `None` when it is missing or does
/// not parse.
fn read_manifest(set: &Path) -> Option<Manifest> {
    let bytes = fs::read(set.join(MANIFEST_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// One set folder as [`list_sets`] lists it.
pub(super) fn read_set(path: &Path) -> Option<BackupSet> {
    let name = path.file_name()?.to_str()?.to_owned();
    let parsed = parse_set_name(&name);
    Some(BackupSet {
        manifest: read_manifest(path),
        reason: parsed.map(|(_, reason)| reason),
        created_at: parsed.map(|(time, _)| time),
        name,
        path: path.to_path_buf(),
    })
}

/// Every backup set folder, newest first. A folder whose name does not read as
/// a set sorts after the dated ones and is listed, but never deleted.
/// `.partial` and `.removing` leftovers are not sets and are not listed.
pub fn list_sets(layout: &Layout) -> Vec<BackupSet> {
    let Ok(entries) = fs::read_dir(&layout.backups) else {
        return Vec::new();
    };
    let mut sets: Vec<BackupSet> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.ends_with(".partial") || name.ends_with(".removing") {
                return None;
            }
            let path = entry.path();
            let parsed = parse_set_name(&name);
            Some(BackupSet {
                manifest: read_manifest(&path),
                reason: parsed.map(|(_, reason)| reason),
                created_at: parsed.map(|(time, _)| time),
                name,
                path,
            })
        })
        .collect();
    sets.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.name.cmp(&a.name))
    });
    sets
}

/// Takes a set and then applies retention, which can only delete sets older than
/// it. The caller holds the operations lock.
pub(super) fn take_locked(
    layout: &Layout,
    reason: Reason,
    now: SystemTime,
) -> Result<BackupSet, Error> {
    let set = create_set_locked(layout, reason, now)?;
    prune_locked(layout, &[set.name.as_str()]);
    Ok(set)
}

/// Takes a set of `reason` and applies retention. Every pre-operation set (V2-D31)
/// is taken through this, on a plain thread.
pub fn take_set(layout: &Layout, reason: Reason, now: SystemTime) -> Result<BackupSet, Error> {
    take_set_about(layout, reason, None, &[], now)
}

/// [`take_set`] whose manifest names what the operation is about, and whose retention
/// also spares the sets in `protect` (the one a restore is reading).
pub(super) fn take_set_about(
    layout: &Layout,
    reason: Reason,
    subject: Option<Subject>,
    protect: &[&str],
    now: SystemTime,
) -> Result<BackupSet, Error> {
    refuse_on_async_runtime()?;
    let _ops = ops_lock();
    let set = create_set_about(layout, reason, subject, now)?;
    let mut spared = vec![set.name.as_str()];
    spared.extend(protect);
    prune_locked(layout, &spared);
    Ok(set)
}

/// Removes an unfinished `.partial` set and a `.removing` set whose deletion did
/// not finish. Neither was ever listed or restorable. Only folders whose names
/// are this module's own (a set name plus the suffix) are touched: anything else
/// in the backups folder is not ours to delete.
fn remove_leftovers(backups: &Path) {
    let Ok(entries) = fs::read_dir(backups) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stem = name
            .strip_suffix(".partial")
            .or_else(|| name.strip_suffix(".removing"));
        let ours = stem.is_some_and(|stem| parse_set_name(stem).is_some());
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_dir(&entry.path());
        }
    }
}

/// Retention (V2-D31). `protect` names sets that survive whatever their age. The
/// degraded marker (see `library/mod.rs`) keeps the sets it covers out of the
/// quotas and out of deletion. Returns the names deleted. The caller holds the
/// operations lock.
pub(super) fn prune_locked(layout: &Layout, protect: &[&str]) -> Vec<String> {
    remove_leftovers(&layout.backups);
    let marker = super::retention_protection(layout);
    let mut daily = Vec::new();
    let mut pre_operation = Vec::new();
    for set in list_sets(layout) {
        let (Some(reason), Some(created), Some(_)) =
            (set.reason, set.created_at, set.manifest.as_ref())
        else {
            continue;
        };
        // A set the user made is theirs to delete.
        if reason == Reason::Manual
            || !marker.may_delete(created)
            || check_copy(&set.path.join(LIBRARY_FILE)).is_err()
        {
            continue;
        }
        if reason == Reason::Daily {
            daily.push(set);
        } else {
            pre_operation.push(set);
        }
    }
    let mut doomed = Vec::new();
    for (index, set) in daily.into_iter().enumerate() {
        if index >= DAILY_KEPT && !protect.contains(&set.name.as_str()) {
            doomed.push(set);
        }
    }
    for (index, set) in pre_operation.into_iter().enumerate() {
        if index >= PRE_OPERATION_KEPT && !protect.contains(&set.name.as_str()) {
            doomed.push(set);
        }
    }
    doomed.sort_by_key(|set| set.created_at);
    let mut deleted = Vec::new();
    for set in doomed {
        match delete_set(&set) {
            Ok(()) => {
                tracing::info!(set = %set.name, "library backup set removed by retention");
                deleted.push(set.name);
            }
            Err(error) => {
                tracing::warn!(set = %set.name, "library backup set could not be removed: {error}");
            }
        }
    }
    deleted
}

/// Deletes a whole set. It is renamed to `.removing` first, so a set that is
/// half removed never looks like a set.
fn delete_set(set: &BackupSet) -> Result<(), Error> {
    let removing = with_suffix(&set.path, ".removing");
    if removing.exists() {
        fs::remove_dir_all(&removing).map_err(|error| Error::io(&removing, error))?;
    }
    fs::rename(&set.path, &removing).map_err(|error| Error::io(&set.path, error))?;
    fs::remove_dir_all(&removing).map_err(|error| Error::io(&removing, error))
}

/// Why the user may not delete a set (BK-D15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lock {
    /// The newest set that restores, while no problem stands.
    Newest,
    /// From before the problem that stands (the degraded marker).
    Problem,
    /// A folder whose name is not a set's: not OxiTide's to delete.
    Foreign,
}

/// The lock of each of `sets` (newest first), in their order. `restores` says whether a
/// set would restore. While a problem stands only the sets from before it are locked: the
/// newest one may hold the problem itself. A damaged set is deletable unless it is from
/// before a problem, when nothing that might still help goes.
pub(super) fn locks(
    layout: &Layout,
    sets: &[BackupSet],
    restores: impl Fn(&BackupSet) -> bool,
) -> Vec<Option<Lock>> {
    let marker = super::retention_protection(layout);
    let mut newest_found = false;
    sets.iter()
        .map(|set| {
            let (Some(created), Some(_)) = (set.created_at, set.reason) else {
                return Some(Lock::Foreign);
            };
            if marker != super::Protection::Absent {
                return (!marker.may_delete(created)).then_some(Lock::Problem);
            }
            if !newest_found && restores(set) {
                newest_found = true;
                return Some(Lock::Newest);
            }
            None
        })
        .collect()
}

/// Deletes the set `name` for the user (BK-D16). A locked set is refused, whatever the
/// caller believes: the locks are worked out again here, under the operations lock.
pub(super) fn delete_named(
    layout: &Layout,
    name: &str,
    restores: impl Fn(&BackupSet) -> bool,
) -> Result<(), Error> {
    refuse_on_async_runtime()?;
    let _ops = ops_lock();
    let sets = list_sets(layout);
    let index = sets
        .iter()
        .position(|set| set.name == name)
        .ok_or_else(|| Error::NoSet(name.to_owned()))?;
    if let Some(lock) = locks(layout, &sets, restores)[index] {
        return Err(Error::Locked(match lock {
            Lock::Newest => "it is the newest backup that restores",
            Lock::Problem => "it is from before the problem that stands",
            Lock::Foreign => "OxiTide did not make this folder",
        }));
    }
    delete_set(&sets[index])?;
    tracing::info!(set = %name, "library backup set deleted by the user");
    Ok(())
}

/// The bytes the files under `path` take. What cannot be read counts as nothing.
pub(super) fn folder_bytes(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            _ => 0,
        })
        .sum()
}

/// The rolling daily set (V2-D31). Taken once the newest daily set is at least a
/// day old, whatever the library's state: while a degraded marker stands,
/// [`prune_locked`] keeps the sets from before it apart from the copies of the
/// degraded library.
pub fn run_daily(layout: &Layout, now: SystemTime) -> Result<Option<BackupSet>, Error> {
    refuse_on_async_runtime()?;
    let _ops = ops_lock();
    let newest = list_sets(layout)
        .iter()
        .filter(|set| set.reason == Some(Reason::Daily))
        .filter_map(|set| set.created_at)
        .max();
    if let Some(newest) = newest {
        // A set stamped in the future counts as due: the clock has moved.
        let age = now.duration_since(newest).unwrap_or(Duration::MAX);
        if age < DAILY_INTERVAL {
            return Ok(None);
        }
    }
    take_locked(layout, Reason::Daily, now).map(Some)
}

/// The newest set whose library copy passes `quick_check` and that this build
/// can read (schema at most `supported`). The automatic restore takes it.
pub(super) fn newest_usable_set(layout: &Layout, supported: u32) -> Option<BackupSet> {
    for set in list_sets(layout) {
        if set.created_at.is_none() {
            continue;
        }
        match check_copy(&set.path.join(LIBRARY_FILE)) {
            Ok(checked) if checked.schema_version <= supported => return Some(set),
            Ok(_) => tracing::warn!(set = %set.name, "backup skipped: written by a newer build"),
            Err(error) => tracing::warn!(set = %set.name, "backup skipped: {error}"),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::testing::{
        day, favorites_in, library_with_playlist, replace_library_with_a_newer_file, Scratch,
    };
    use super::super::{dismiss_warning, open, LibraryWarning};
    use super::*;

    /// Takes a set at `when` days after the fixed clock.
    fn take_at(layout: &Layout, reason: Reason, when: u64) -> BackupSet {
        take_set(layout, reason, day(when)).expect("a set")
    }

    fn names_of(layout: &Layout) -> Vec<String> {
        list_sets(layout).into_iter().map(|set| set.name).collect()
    }

    fn count_of(layout: &Layout, reason: Reason) -> usize {
        list_sets(layout)
            .iter()
            .filter(|set| set.reason == Some(reason))
            .count()
    }

    #[test]
    fn stamps_are_utc_sortable_and_legal_on_windows() {
        let stamp = stamp(day(0));
        assert_eq!(stamp, "20270115T080000Z");
        assert!(!stamp.contains(':'));
        assert_eq!(parse_stamp(&stamp), Some(day(0)));
        assert_eq!(rfc3339(day(0)), "2027-01-15T08:00:00Z");
        assert!(stamp < self::stamp(day(1)), "sorts by time");
        assert_eq!(
            self::stamp(UNIX_EPOCH + Duration::from_secs(951_914_096)),
            "20000301T123456Z",
            "a leap-year day"
        );
        assert_eq!(
            self::stamp(UNIX_EPOCH + Duration::from_secs(1_794_441_600)),
            "20261112T000000Z"
        );
        for bad in [
            "20270115T08:00:00Z",
            "2027-01-15T080000Z",
            "20271315T000000Z",
        ] {
            assert_eq!(parse_stamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn set_names_read_their_reason_and_a_same_second_counter() {
        assert_eq!(
            parse_set_name("20270115T080000Z-daily"),
            Some((day(0), Reason::Daily))
        );
        assert_eq!(
            parse_set_name("20270115T080000Z-migration-1x").map(|(_, r)| r),
            Some(Reason::Migration1x)
        );
        assert_eq!(
            parse_set_name("20270115T080000Z-migration").map(|(_, r)| r),
            Some(Reason::Migration)
        );
        assert_eq!(
            parse_set_name("20270115T080000Z-migration-1x-2").map(|(_, r)| r),
            Some(Reason::Migration1x)
        );
        assert_eq!(parse_set_name("20270115T080000Z-unknown"), None);
        assert_eq!(parse_set_name("my-notes"), None);
        assert_eq!(parse_set_name("20270115T080000Z-daily-x"), None);
    }

    #[test]
    fn a_set_passes_quick_check_and_its_manifest_counts_match() {
        let scratch = Scratch::new("set");
        let layout = scratch.layout();
        std::fs::write(scratch.config().join("session.json"), b"{\"queue\":[]}").expect("session");
        std::fs::write(
            scratch.config().join("history.jsonl"),
            b"{\"a\":1}\n{\"a\":2}\n{\"partial",
        )
        .expect("history");
        drop(library_with_playlist(&layout));

        let set = take_at(&layout, Reason::Daily, 0);
        assert_eq!(set.name, "20270115T080000Z-daily");
        let manifest = set.manifest.as_ref().expect("manifest");
        assert_eq!(manifest.version, 1);
        assert_eq!(
            manifest.schema_version,
            super::super::schema::supported_version()
        );
        assert_eq!(manifest.reason, "daily");
        assert_eq!(manifest.created_at, "2027-01-15T08:00:00Z");
        assert_eq!(
            manifest.counts,
            Counts {
                favorites: 3,
                playlists: 1,
                playlist_entries: 2
            }
        );
        let names: Vec<&str> = manifest
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, ["library.db", "history.jsonl", "session.json"]);

        let copy = set.path.join("library.db");
        let connection = open_read_only(&copy).expect("open the copy");
        assert_eq!(
            quick_check(&connection).expect("check"),
            None,
            "the copy passes"
        );
        assert_eq!(counts_of(&connection).expect("counts"), manifest.counts);
        drop(connection);
        assert_eq!(favorites_in(&copy).len(), 3);

        let history = std::fs::read(set.path.join("history.jsonl")).expect("history copy");
        assert_eq!(
            history, b"{\"a\":1}\n{\"a\":2}\n",
            "copied through the last newline"
        );
        for file in &manifest.files {
            let bytes = std::fs::read(set.path.join(&file.name)).expect("file in the set");
            assert_eq!(bytes.len() as u64, file.bytes, "{}", file.name);
            assert_eq!(sha256_hex(&bytes), file.sha256, "{}", file.name);
        }

        let text = std::fs::read_to_string(set.path.join(MANIFEST_FILE)).expect("manifest");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        for key in [
            "version",
            "app_version",
            "schema_version",
            "reason",
            "created_at",
            "counts",
            "files",
        ] {
            assert!(value.get(key).is_some(), "the manifest has {key}");
        }
    }

    #[test]
    fn a_set_that_fails_halfway_leaves_no_folder() {
        let scratch = Scratch::new("half");
        let mut layout = scratch.layout();
        drop(library_with_playlist(&layout));
        // A protected path that is a folder cannot be read: the set fails last.
        layout.protected.push(ProtectedFile {
            name: "session.json",
            path: scratch.root().to_path_buf(),
        });

        let error = take_set(&layout, Reason::Daily, day(0)).expect_err("the set must fail");
        assert!(matches!(error, Error::Io { .. }), "{error:?}");
        assert!(list_sets(&layout).is_empty(), "nothing is listed");
        let leftovers = std::fs::read_dir(&layout.backups)
            .map(|entries| entries.flatten().count())
            .unwrap_or(0);
        assert_eq!(leftovers, 0, "no partial folder is left behind");
    }

    #[test]
    fn retention_keeps_seven_daily_and_five_pre_operation_sets() {
        let scratch = Scratch::new("quota");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        for when in 0..9 {
            take_at(&layout, Reason::Daily, when);
        }
        assert_eq!(
            count_of(&layout, Reason::Daily),
            7,
            "the 7 newest daily sets"
        );
        let oldest = list_sets(&layout)
            .iter()
            .filter(|set| set.reason == Some(Reason::Daily))
            .filter_map(|set| set.created_at)
            .min();
        assert_eq!(oldest, Some(day(2)), "the two oldest went");

        for when in 10..17 {
            take_at(&layout, Reason::Migration, when);
        }
        assert_eq!(
            count_of(&layout, Reason::Migration),
            5,
            "the 5 newest pre-operation sets"
        );
        assert_eq!(
            count_of(&layout, Reason::Daily),
            7,
            "pre-operation sets do not take the daily sets' places"
        );
    }

    #[test]
    fn retention_never_deletes_an_unreadable_or_damaged_set() {
        let scratch = Scratch::new("keep-bad");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        // A folder whose name does not read, and a dated one with no manifest.
        std::fs::create_dir_all(layout.backups.join("my-notes")).expect("notes");
        let no_manifest = layout.backups.join("20000101T000000Z-daily");
        std::fs::create_dir_all(&no_manifest).expect("dated folder");
        std::fs::write(no_manifest.join("library.db"), b"x").expect("copy");
        // The oldest good-looking daily set, with its copy then damaged.
        let damaged = take_at(&layout, Reason::Daily, 0);
        std::fs::write(damaged.path.join("library.db"), vec![7_u8; 4_096]).expect("damage");
        for when in 1..10 {
            take_at(&layout, Reason::Daily, when);
        }

        assert!(
            layout.backups.join("my-notes").exists(),
            "a name that does not read"
        );
        assert!(no_manifest.exists(), "a set without a manifest");
        assert!(
            damaged.path.exists(),
            "a damaged set, though it is old and beyond the quota"
        );
    }

    #[test]
    fn the_last_good_set_is_never_the_one_deleted() {
        let scratch = Scratch::new("last-good");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        let only_good = take_at(&layout, Reason::Daily, 0);
        for when in 1..=8 {
            let set = take_at(&layout, Reason::Daily, when);
            std::fs::write(set.path.join("library.db"), vec![0_u8; 4_096]).expect("damage");
        }
        let deleted = prune_locked(&layout, &[]);
        assert!(!deleted.contains(&only_good.name), "{deleted:?}");
        assert!(only_good.path.exists());
    }

    #[test]
    fn retention_removes_only_its_own_leftovers() {
        let scratch = Scratch::new("own-leftovers");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        let ours = layout.backups.join("20270101T000000Z-daily.partial");
        let theirs = layout.backups.join("my-notes.partial");
        std::fs::create_dir_all(&ours).expect("our leftover");
        std::fs::create_dir_all(&theirs).expect("a user folder");
        std::fs::write(theirs.join("keep.txt"), b"not ours").expect("file");

        take_at(&layout, Reason::Daily, 0);

        assert!(!ours.exists(), "our unfinished set is removed");
        assert!(
            theirs.join("keep.txt").exists(),
            "a folder that is not ours is kept"
        );
    }

    #[test]
    fn list_sets_is_newest_first_and_hides_leftovers() {
        let scratch = Scratch::new("list");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        take_at(&layout, Reason::Daily, 1);
        take_at(&layout, Reason::Restore, 3);
        take_at(&layout, Reason::Daily, 2);
        std::fs::create_dir_all(layout.backups.join("20270101T000000Z-daily.partial"))
            .expect("partial");
        std::fs::create_dir_all(layout.backups.join("20270101T000000Z-daily.removing"))
            .expect("removing");
        std::fs::create_dir_all(layout.backups.join("zz-notes")).expect("notes");

        assert_eq!(
            names_of(&layout),
            [
                "20270118T080000Z-restore",
                "20270117T080000Z-daily",
                "20270116T080000Z-daily",
                "zz-notes",
            ]
        );
    }

    /// Seven daily sets from before the library went degraded, then a newer file in
    /// its place: the next open is a `Newer` start and writes the marker. Returns
    /// the names of the seven sets.
    fn seven_sets_then_a_newer_library(layout: &Layout) -> Vec<String> {
        drop(library_with_playlist(layout));
        for when in 0..7 {
            take_at(layout, Reason::Daily, when);
        }
        let before = names_of(layout);
        replace_library_with_a_newer_file(layout);
        let library = open(layout, day(7)).expect("open");
        assert!(
            matches!(library.warning(), Some(LibraryWarning::Newer { .. })),
            "{:?}",
            library.warning()
        );
        drop(library);
        before
    }

    /// The daily sets' names, newest first, optionally only those taken at or
    /// after `from`.
    fn daily_names(layout: &Layout, from: Option<SystemTime>) -> Vec<String> {
        list_sets(layout)
            .into_iter()
            .filter(|set| set.reason == Some(Reason::Daily))
            .filter(|set| {
                from.is_none_or(|from| set.created_at.is_some_and(|created| created >= from))
            })
            .map(|set| set.name)
            .collect()
    }

    /// The names of the daily sets taken on the given days, newest first.
    fn daily_names_on(days: std::ops::Range<u64>) -> Vec<String> {
        days.rev()
            .map(|when| format!("{}-daily", stamp(day(when))))
            .collect()
    }

    #[test]
    fn a_daily_set_is_taken_once_a_day_whatever_the_warning() {
        let scratch = Scratch::new("daily");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));

        let first = run_daily(&layout, day(0)).expect("daily");
        assert!(first.is_some(), "no daily set yet, so one is due");
        assert!(
            run_daily(&layout, day(0) + Duration::from_secs(23 * 3_600))
                .expect("daily")
                .is_none(),
            "not due within 24 hours"
        );
        assert!(
            run_daily(&layout, day(1) + Duration::from_secs(3_600))
                .expect("daily")
                .is_some(),
            "due after 24 hours"
        );

        // A degraded marker does not stop the rolling set.
        std::fs::write(
            layout.marker(),
            r#"{"version":1,"since":"2027-01-15T08:00:00Z","kind":"lost","reason":"x","moved_to":null}"#,
        )
        .expect("marker");
        assert!(
            run_daily(&layout, day(3)).expect("daily").is_some(),
            "taken with the marker present"
        );
    }

    #[test]
    fn eight_days_of_daily_sets_never_delete_a_set_from_before_the_marker() {
        let scratch = Scratch::new("marker-keeps");
        let layout = scratch.layout();
        let before = seven_sets_then_a_newer_library(&layout);
        for when in 8..16 {
            run_daily(&layout, day(when))
                .expect("daily")
                .expect("due a day after the last");
        }
        let names = names_of(&layout);
        for name in &before {
            assert!(
                names.contains(name),
                "{name} predates the marker and is kept"
            );
        }
        assert_eq!(
            daily_names(&layout, Some(day(7))),
            daily_names_on(9..16),
            "the sets from after the marker follow the 7 + 5 rule among themselves"
        );
    }

    #[test]
    fn dismissing_the_warning_lets_the_old_sets_age_out_by_the_normal_rule() {
        let scratch = Scratch::new("dismiss");
        let layout = scratch.layout();
        let before = seven_sets_then_a_newer_library(&layout);
        for when in 8..16 {
            run_daily(&layout, day(when))
                .expect("daily")
                .expect("due a day after the last");
        }
        assert!(names_of(&layout).contains(&before[0]), "still protected");

        dismiss_warning(&layout).expect("dismiss");
        dismiss_warning(&layout).expect("dismissing again changes nothing");
        assert!(!layout.marker().exists());
        prune_locked(&layout, &[]);

        assert_eq!(
            daily_names(&layout, None),
            daily_names_on(9..16),
            "the 7 newest daily sets remain, and the older ones are gone"
        );
    }

    #[test]
    fn an_unreadable_marker_keeps_every_set() {
        let scratch = Scratch::new("marker-unreadable");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        // Nine sets with no pruning between them: two of them are over the quota.
        for when in 0..9 {
            create_set_locked(&layout, Reason::Daily, day(when)).expect("a set");
        }
        for marker in [
            "not json at all",
            r#"{"version":1,"kind":"lost","reason":"x","moved_to":null}"#,
            r#"{"version":1,"since":"yesterday","kind":"lost","reason":"x","moved_to":null}"#,
        ] {
            std::fs::write(layout.marker(), marker).expect("marker");
            assert!(
                prune_locked(&layout, &[]).is_empty(),
                "nothing is deleted under {marker}"
            );
        }
        assert_eq!(daily_names(&layout, None).len(), 9);
        run_daily(&layout, day(9)).expect("daily").expect("due");
        assert_eq!(
            daily_names(&layout, None).len(),
            10,
            "the new set is kept too"
        );
    }

    #[test]
    fn rfc3339_reads_what_it_writes_and_rejects_other_text() {
        assert_eq!(parse_rfc3339(&rfc3339(day(0))), Some(day(0)));
        for bad in [
            "",
            "2027-01-15 08:00:00Z",
            "2027-01-15T08:00:00+01:00",
            "2027-13-15T08:00:00Z",
            "yesterday",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_protected_set_survives_retention_whatever_its_age() {
        let scratch = Scratch::new("protect");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        // Six pre-operation sets with no pruning between them: the oldest is
        // beyond the quota of five.
        let oldest = take_locked_without_prune(&layout, Reason::Restore, 0);
        for when in 1..6 {
            take_locked_without_prune(&layout, Reason::Restore, when);
        }
        assert_eq!(count_of(&layout, Reason::Restore), 6);

        let deleted = prune_locked(&layout, &[oldest.name.as_str()]);
        assert!(deleted.is_empty(), "the protected set is kept: {deleted:?}");
        assert!(oldest.path.exists());

        let deleted = prune_locked(&layout, &[]);
        assert_eq!(deleted.len(), 1, "without protection it goes: {deleted:?}");
        assert_eq!(deleted[0], oldest.name);
    }

    fn take_locked_without_prune(layout: &Layout, reason: Reason, when: u64) -> BackupSet {
        create_set_locked(layout, reason, day(when)).expect("a set")
    }

    #[test]
    fn pre_operation_sets_are_pruned_by_their_own_quota() {
        let scratch = Scratch::new("pre-only");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        for when in 0..6 {
            take_at(&layout, Reason::Restore, when);
        }
        take_at(&layout, Reason::Daily, 7);
        assert_eq!(count_of(&layout, Reason::Restore), 5);
        assert_eq!(count_of(&layout, Reason::Daily), 1);
    }
}
