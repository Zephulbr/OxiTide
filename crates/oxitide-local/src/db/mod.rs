//! File-level SQLite helpers shared by the Local index (`local.db`) and the
//! app's `library.db` (V2-D23, V2-D31).
//!
//! Nothing here knows about music or about any particular schema. One
//! [`Database`] says where a file lives, which migrations this build knows
//! and how much durability to pay for; [`Writer::spawn`] opens it with WAL,
//! runs a quick check, applies the missing migrations and then owns the one
//! write connection on its own thread.
//!
//! # Threads
//!
//! No `rusqlite` call made by this module runs on the async runtime: opening,
//! checking, migrating and every write happen on the writer thread. Reads are
//! the caller's business (the index uses its own read-only connection), so
//! call them from a blocking context, never from an async runtime thread.
//!
//! # An unusable file
//!
//! [`Writer::spawn`] reports a file from a newer build ([`OpenOutcome::Newer`])
//! or a damaged one ([`OpenOutcome::Corrupt`]) as data and leaves it
//! untouched: the policy (rebuild a cache, restore a backup) belongs to the
//! caller. [`rename_newer`] and [`rename_corrupt`] move such a file aside,
//! with its `-wal` and `-shm` files and without ever overwriting or deleting
//! anything.

use std::any::Any;
use std::fs;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, TransactionBehavior};

// The app opens `library.db` and its backups through this same `rusqlite`, so
// both sides of a copy or a restore use one SQLite build.
pub use rusqlite;

/// How long a connection waits for a lock before failing. One process owns
/// one writer per file, so this only covers a reader holding a checkpoint.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// What SQLite pays for on every commit (V2-D31): `Full` for irreplaceable
/// data (`library.db`), `Normal` for a scan burst that a rescan can rebuild
/// (`local.db`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synchronous {
    Normal,
    Full,
}

impl Synchronous {
    fn as_pragma(self) -> &'static str {
        match self {
            Synchronous::Normal => "NORMAL",
            Synchronous::Full => "FULL",
        }
    }
}

/// One schema step. `sql` and the matching `PRAGMA user_version` run in one
/// transaction, so a migration either lands whole or not at all.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub sql: &'static str,
}

/// One database file and the schema this build expects.
#[derive(Debug, Clone)]
pub struct Database {
    path: PathBuf,
    migrations: &'static [Migration],
    synchronous: Synchronous,
}

impl Database {
    /// `migrations` must be ordered by strictly increasing version starting at
    /// 1; [`Writer::spawn`] rejects anything else instead of guessing.
    pub fn new(
        path: impl Into<PathBuf>,
        migrations: &'static [Migration],
        synchronous: Synchronous,
    ) -> Self {
        Self {
            path: path.into(),
            migrations,
            synchronous,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The schema version this build writes.
    pub fn supported_version(&self) -> u32 {
        self.migrations
            .last()
            .map_or(0, |migration| migration.version)
    }
}

/// Why a database file could not be opened or worked on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// WAL is part of the contract (V2-D23); a filesystem that refuses it is
    /// not used for library data rather than silently running with a rollback
    /// journal.
    #[error("{path:?} did not accept WAL: SQLite kept {mode}")]
    NotWal { path: PathBuf, mode: String },
    #[error("schema migrations are not ordered by increasing version starting at 1")]
    Migrations,
    #[error("cannot start the database thread: {0}")]
    Thread(#[source] io::Error),
    #[error("the database writer has stopped")]
    Closed,
    #[error("a database job panicked: {0}")]
    Panicked(String),
}

/// The result of opening one database file.
///
/// `Newer` and `Corrupt` are not errors: the file is untouched and the caller
/// decides whether to rebuild or restore it (V2-D31).
#[derive(Debug)]
pub enum OpenOutcome {
    /// Open, checked and migrated; the writer is running.
    Ready(Writer),
    /// Written by a newer build; the file is left untouched.
    Newer { found: u32, supported: u32 },
    /// Not a database, or `quick_check` found damage; the file is left
    /// untouched.
    Corrupt { reason: String },
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// The one writer thread of one database file (V2-D23).
///
/// Jobs run one at a time in submission order on the thread that owns the
/// write connection. Dropping the writer closes the queue, lets the thread
/// drain it, closes the connection and joins: dropping is safe from an async
/// runtime because the thread never touches it.
#[derive(Debug)]
pub struct Writer {
    jobs: Option<Sender<Job>>,
    handle: Option<JoinHandle<()>>,
    path: PathBuf,
}

impl Writer {
    /// Starts the writer thread for `database` and blocks until it has opened,
    /// checked and migrated the file.
    pub fn spawn(database: Database) -> Result<OpenOutcome, Error> {
        validate_migrations(database.migrations)?;
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), Started>>(1);
        let path = database.path.clone();
        let thread_path = path.clone();
        let name = format!(
            "oxitide-db-{}",
            thread_path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_else(|| "sqlite".into())
        );
        let handle = thread::Builder::new()
            .name(name)
            .spawn(move || match open_and_migrate(&database) {
                Ok(mut connection) => {
                    if ready_tx.send(Ok(())).is_err() {
                        return;
                    }
                    // The sender is dropped when the caller drops the writer;
                    // buffered jobs still run before the loop ends.
                    for job in job_rx {
                        job(&mut connection);
                    }
                }
                Err(Started::Newer { found, supported }) => {
                    let _ = ready_tx.send(Err(Started::Newer { found, supported }));
                }
                Err(Started::Corrupt { reason }) => {
                    let _ = ready_tx.send(Err(Started::Corrupt { reason }));
                }
                Err(Started::Failed(error)) => {
                    let _ = ready_tx.send(Err(Started::Failed(error)));
                }
            })
            .map_err(Error::Thread)?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(OpenOutcome::Ready(Writer {
                jobs: Some(job_tx),
                handle: Some(handle),
                path,
            })),
            Ok(Err(Started::Newer { found, supported })) => {
                let _ = handle.join();
                Ok(OpenOutcome::Newer { found, supported })
            }
            Ok(Err(Started::Corrupt { reason })) => {
                let _ = handle.join();
                Ok(OpenOutcome::Corrupt { reason })
            }
            Ok(Err(Started::Failed(error))) => {
                let _ = handle.join();
                Err(error)
            }
            // The thread died before it could report: a panic in the open path.
            Err(_) => {
                let _ = handle.join();
                Err(Error::Panicked(
                    "the database writer stopped while opening".to_owned(),
                ))
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Queues `job` and waits for its result. A failed job reports its
    /// `rusqlite` error; a panicking job is caught and reported as
    /// [`Error::Panicked`], and the writer keeps serving jobs.
    pub fn submit<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, Error>
    where
        T: Send + 'static,
    {
        let Some(jobs) = &self.jobs else {
            return Err(Error::Closed);
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let wrapped = move |connection: &mut Connection| {
            let reply = match catch_unwind(AssertUnwindSafe(|| job(connection))) {
                Ok(result) => result.map_err(Error::Sqlite),
                Err(panic) => Err(Error::Panicked(panic_message(panic))),
            };
            let _ = reply_tx.send(reply);
        };
        jobs.send(Box::new(wrapped)).map_err(|_| Error::Closed)?;
        reply_rx.recv().map_err(|_| Error::Closed)?
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Close the queue before joining: the thread drains queued jobs and
        // returns once nothing can arrive, which is what makes `join` finish.
        drop(self.jobs.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Where the thread's open attempt ended.
enum Started {
    Newer { found: u32, supported: u32 },
    Corrupt { reason: String },
    Failed(Error),
}

impl From<Error> for Started {
    fn from(error: Error) -> Self {
        Started::Failed(error)
    }
}

impl From<rusqlite::Error> for Started {
    fn from(error: rusqlite::Error) -> Self {
        Started::Failed(Error::Sqlite(error))
    }
}

fn validate_migrations(migrations: &[Migration]) -> Result<(), Error> {
    let mut last = 0;
    for migration in migrations {
        if migration.version <= last {
            return Err(Error::Migrations);
        }
        last = migration.version;
    }
    // A version is only meaningful once there is something at version 1.
    if migrations.first().is_some_and(|first| first.version != 1) {
        return Err(Error::Migrations);
    }
    Ok(())
}

/// Opens, checks and migrates the file. Runs on the writer thread.
fn open_and_migrate(database: &Database) -> Result<Connection, Started> {
    let mut connection = Connection::open(&database.path)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;

    // The version and the quick check come before any persistent pragma, so a
    // file from a newer build or a damaged one is reported without a write.
    let supported = database.supported_version();
    let found: i64 =
        classify(connection.pragma_query_value(None, "user_version", |row| row.get(0)))?;
    let Ok(found) = u32::try_from(found) else {
        return Err(Started::Corrupt {
            reason: format!("impossible schema version {found}"),
        });
    };
    if found > supported {
        return Err(Started::Newer { found, supported });
    }

    quick_check(&connection)?;

    let mode: String =
        classify(
            connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0)),
        )?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(Started::Failed(Error::NotWal {
            path: database.path.clone(),
            mode,
        }));
    }
    connection.pragma_update(None, "synchronous", database.synchronous.as_pragma())?;
    connection.pragma_update(None, "foreign_keys", "ON")?;

    for migration in database
        .migrations
        .iter()
        .filter(|migration| migration.version > found)
    {
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Error::from)?;
        transaction.execute_batch(migration.sql)?;
        transaction.pragma_update(None, "user_version", i64::from(migration.version))?;
        transaction.commit().map_err(Error::from)?;
    }
    Ok(connection)
}

/// `PRAGMA quick_check` (V2-D23): cheap enough to run on every open, unlike
/// the full `integrity_check`.
fn quick_check(connection: &Connection) -> Result<(), Started> {
    let mut statement = classify(connection.prepare("PRAGMA quick_check"))?;
    let rows = classify(statement.query_map([], |row| row.get::<_, String>(0)))?;
    let mut problems = Vec::new();
    for row in rows {
        let problem = classify(row)?;
        if problem != "ok" {
            problems.push(problem);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Started::Corrupt {
            reason: problems.join("; "),
        })
    }
}

/// A SQLite failure that means the file is damaged becomes
/// [`Started::Corrupt`]; anything else (a lock, permissions) stays a hard
/// error, because renaming the file would not fix it.
fn classify<T>(result: rusqlite::Result<T>) -> Result<T, Started> {
    result.map_err(|error| {
        if is_damage(&error) {
            Started::Corrupt {
                reason: error.to_string(),
            }
        } else {
            Started::Failed(Error::Sqlite(error))
        }
    })
}

/// Whether a SQLite error means the file itself is damaged, as opposed to an
/// environment problem (a lock, permissions) that a rename would not fix.
fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(
                failure.code,
                ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
            )
    )
}

/// Moves a file from a newer build aside as `<file>.newer-v<N>`, with its
/// `-wal` and `-shm` files, and returns the new path.
pub fn rename_newer(path: &Path, found: u32) -> io::Result<PathBuf> {
    rename_aside(path, &format!("newer-v{found}"))
}

/// Moves a damaged file aside as `<file>.corrupt-<UTC timestamp>` and returns
/// the new path. Nothing is ever deleted.
pub fn rename_corrupt(path: &Path) -> io::Result<PathBuf> {
    rename_aside(
        path,
        &format!("corrupt-{}", utc_timestamp(SystemTime::now())),
    )
}

fn rename_aside(path: &Path, suffix: &str) -> io::Result<PathBuf> {
    let Some(file_name) = path.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the database path has no file name",
        ));
    };
    let mut target_name = file_name.to_owned();
    target_name.push(format!(".{suffix}"));
    let mut target = path.with_file_name(&target_name);
    let mut counter = 1_u32;
    while target.exists() || sidecar(&target, "-wal").exists() || sidecar(&target, "-shm").exists()
    {
        target_name = file_name.to_owned();
        target_name.push(format!(".{suffix}-{counter}"));
        target = path.with_file_name(&target_name);
        counter += 1;
    }

    // The database goes first: a WAL or SHM file that fails to move leaves the
    // renamed database intact and only stale sidecars behind.
    fs::rename(path, &target)?;
    for suffix in ["-wal", "-shm"] {
        let from = sidecar(path, suffix);
        if from.exists() {
            fs::rename(&from, sidecar(&target, suffix))?;
        }
    }
    Ok(target)
}

/// `<path>-wal`, `<path>-shm` and the like.
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// `YYYYMMDDTHHMMSSZ`, sortable and legal on every filesystem.
fn utc_timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0);
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX);
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Howard Hinnant's `civil_from_days`: a proleptic Gregorian date from a day
/// count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn panic_message(panic: Box<dyn Any + Send>) -> String {
    if let Some(message) = panic.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_timestamps_are_sortable_and_legal() {
        assert_eq!(
            utc_timestamp(UNIX_EPOCH),
            "19700101T000000Z",
            "the epoch is the start of the format"
        );
        assert_eq!(
            utc_timestamp(UNIX_EPOCH + Duration::from_secs(951_914_096)),
            "20000301T123456Z",
            "a leap-year day"
        );
        assert_eq!(
            utc_timestamp(UNIX_EPOCH + Duration::from_secs(1_794_441_600)),
            "20261112T000000Z",
        );
    }

    #[test]
    fn sidecars_append_to_the_whole_file_name() {
        assert_eq!(
            sidecar(Path::new("data/local.db"), "-wal"),
            PathBuf::from("data/local.db-wal")
        );
    }

    #[test]
    fn a_path_without_a_file_name_is_rejected() {
        let error = rename_aside(Path::new(".."), "corrupt-x").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
