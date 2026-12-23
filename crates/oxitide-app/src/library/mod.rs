//! `library.db`, the app-owned database of what cannot be rebuilt: OxiTide
//! playlists and local favorites (V2-D12, V2-D21, V2-D23) and, from M5, the
//! tag-health ignores (V2-D40). Local favorites (`favorites`), OxiTide playlists
//! (`playlists`) and the tag-health ignores (`tag_health`) are written here.
//!
//! # Opening (V2-D31)
//!
//! [`open`] reads the file through read-only connections before a writer ever
//! touches it, so a newer or damaged file is only renamed, never checkpointed or
//! migrated:
//!
//! | The file | What happens |
//! |---|---|
//! | missing, or empty, and no usable backup | created (or left) empty, no warning |
//! | missing, or empty, and a usable backup | the newest backup whose copy passes `quick_check` is restored; warning `Restored` |
//! | written by a newer build | renamed `library.db.newer-v<N>`, an empty library starts; warning `Newer` |
//! | not a database, or `quick_check` fails | renamed `library.db.corrupt-<ts>` (never deleted); the newest usable backup is restored, else an empty library starts; warning `Restored` or `Lost` |
//! | current, older than this build | a `migration` backup set is taken first; then migrated |
//!
//! A `Newer` or `Lost` start leaves a marker beside the file
//! (`library.degraded.json`) with the time it was written, `since`. While it
//! exists the warning comes back on every start, daily backups go on, and
//! retention keeps every set created before `since`: the copies from before the
//! library went degraded are never pushed out by copies of the degraded library.
//! Only the sets taken since count towards the quotas. A marker that does not
//! read keeps every set. A restore clears the marker only when the set it restored
//! was created before `since`: restoring a copy from after `since` leaves the
//! marker standing, so the older copies stay protected, and an unreadable marker
//! never clears on restore. [`dismiss_warning`] removes the marker, after which the
//! old sets age out by the normal rule.
//!
//! # Threads
//!
//! Every call that opens, backs up or restores the file must run off the async
//! runtime (V2-D23); [`open`] refuses to run on one and says so.

pub(crate) mod admin;
pub(crate) mod backup;
pub(crate) mod earlier;
pub(crate) mod favorites;
pub(crate) mod m3u8;
pub(crate) mod parts;
pub(crate) mod playlists;
mod restore;
mod schema;
pub(crate) mod tag_health;

use std::fs;
use std::future::Future;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use oxitide_local::db::{self, rusqlite, Migration, OpenOutcome, Synchronous};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::config;
use crate::history;
use crate::session;
use crate::state::AppState;
use crate::track_flags;
use backup::{Counts, Reason};

/// The file a degraded library leaves beside `library.db` (see the module doc).
const MARKER_FILE: &str = "library.degraded.json";

/// Where the library and its backup sets live (V2-D31). The startup wiring fills
/// it from the identity's folders ([`app_layout`]); tests point it at a
/// temporary folder.
#[derive(Debug, Clone)]
pub struct Layout {
    /// `library.db`, in the config directory beside `session.json`.
    pub database: PathBuf,
    /// `backups/`, in the data root.
    pub backups: PathBuf,
    /// The protected state files each set copies (V2-D31), in manifest order.
    pub protected: Vec<ProtectedFile>,
}

/// One protected state file: its name inside a set and where it lives.
#[derive(Debug, Clone)]
pub struct ProtectedFile {
    pub name: &'static str,
    pub path: PathBuf,
}

impl Layout {
    fn marker(&self) -> PathBuf {
        self.database.with_file_name(MARKER_FILE)
    }
}

/// What opening `library.db` had to do, for the notice the UI shows (V2-D31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryWarning {
    /// Written by a newer build. The file was moved aside, and the library
    /// started empty; restoring a backup in Settings is the way back.
    Newer {
        found: u32,
        supported: u32,
        moved_to: PathBuf,
    },
    /// Damaged, or missing while backups existed: the newest good backup was
    /// restored. `moved_to` is the damaged file, when there was one; `backup_at`
    /// is when the set was taken.
    Restored {
        reason: String,
        moved_to: Option<PathBuf>,
        set: String,
        backup_at: SystemTime,
    },
    /// Damaged and no backup could be restored: the library started empty, so
    /// playlists and local favorites from before are gone. The damaged file is
    /// kept at `moved_to`.
    Lost {
        reason: String,
        moved_to: Option<PathBuf>,
    },
}

/// Why `library.db` could not be opened or backed up. A damaged file is not an
/// error here: the policy handles it and reports a [`LibraryWarning`].
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {source}", .path.display())]
    Sqlite {
        path: PathBuf,
        #[source]
        source: rusqlite::Error,
    },
    #[error("{}: {reason}", .path.display())]
    Damaged { path: PathBuf, reason: String },
    #[error(transparent)]
    Database(#[from] db::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("the library is opened and backed up off the async runtime only (V2-D23)")]
    OnAsyncRuntime,
    #[error("library.db changed while it was being opened; nothing was moved")]
    Changed,
    #[error("no backup set named {0}")]
    NoSet(String),
    #[error("the restore was refused: {0}")]
    Refused(String),
    #[error("this backup cannot be deleted: {0}")]
    Locked(&'static str),
    #[error("the backup before a schema migration failed, so the migration did not run: {0}")]
    MigrationBackup(Box<Error>),
    #[error("the restore failed: {source} (every change it made was undone: {rolled_back})")]
    Restore {
        source: Box<Error>,
        rolled_back: bool,
    },
}

impl Error {
    pub(super) fn io(path: &Path, source: io::Error) -> Self {
        Error::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    pub(super) fn sqlite(path: &Path, source: rusqlite::Error) -> Self {
        Error::Sqlite {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// The app's `library.db` as `AppState` holds it. `NotReady` until the startup
/// thread has tried; a file that cannot be opened is `Failed` and is left alone.
#[derive(Debug, Default)]
pub enum LibraryStatus {
    #[default]
    NotReady,
    Open(Arc<Library>),
    Failed(String),
}

/// The open file: its one write connection (`Synchronous::Full`, V2-D31), its
/// read connection, and what opening it had to do.
///
/// `reader` is declared before `writer`, so it is closed and joined first: the
/// writer is then the last connection, and its close checkpoints the WAL.
#[derive(Debug)]
pub struct Library {
    reader: Reader,
    writer: db::Writer,
    warning: Option<LibraryWarning>,
}

impl Library {
    pub fn path(&self) -> &Path {
        self.writer.path()
    }

    /// What opening the file had to do; `None` when it was current.
    pub fn warning(&self) -> Option<&LibraryWarning> {
        self.warning.as_ref()
    }

    /// The row counts of the three tables, read on the read connection. Blocking:
    /// call it off the async runtime (V2-D23).
    pub fn counts(&self) -> Result<Counts, Error> {
        self.reader.call(backup::counts_of)
    }

    /// Runs `job` on the read connection and returns a future for its answer. The
    /// future owns its channel, so it can be awaited on any thread (V2-D23).
    pub(crate) fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T, Error>> + Send + 'static {
        self.reader.run(job)
    }

    /// [`Library::read`] for a plain thread: runs `job` on the read connection and waits.
    /// Blocking: never call it from an async runtime thread (V2-D23).
    pub(crate) fn read_blocking<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, Error> {
        self.reader.call(job)
    }

    /// Runs `job` on the writer thread and waits for it. Blocking: from async code,
    /// call it inside `spawn_blocking` (V2-D23).
    pub(crate) fn write<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, Error> {
        self.writer.submit(job).map_err(Error::Database)
    }
}

type ReadJob = Box<dyn FnOnce(&Connection) + Send>;

/// The read-only connection to `library.db` and the thread that runs reads on it
/// (V2-D23). A read never goes through the writer's queue, and in WAL mode it
/// proceeds while a write commits, so a read does not wait behind a write. Jobs
/// answer through a reply channel; a job that fails or panics answers with its
/// error and the thread keeps serving.
#[derive(Debug)]
struct Reader {
    jobs: Option<mpsc::Sender<ReadJob>>,
    handle: Option<JoinHandle<()>>,
}

impl Reader {
    fn spawn(connection: Connection) -> io::Result<Self> {
        let (jobs, received) = mpsc::channel::<ReadJob>();
        let handle = thread::Builder::new()
            .name("oxitide-library-read".to_owned())
            .spawn(move || {
                for job in received {
                    job(&connection);
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            handle: Some(handle),
        })
    }

    /// Queues `job` and returns the receiver for its answer. If the thread has
    /// stopped, the receiver's sender is dropped with the job and the answer is
    /// [`db::Error::Closed`].
    fn send<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> oneshot::Receiver<Result<T, Error>> {
        let (reply, answer) = oneshot::channel();
        let work: ReadJob = Box::new(move |connection: &Connection| {
            let outcome = match catch_unwind(AssertUnwindSafe(|| job(connection))) {
                Ok(result) => result.map_err(|error| Error::Database(db::Error::Sqlite(error))),
                Err(_) => Err(Error::Database(db::Error::Panicked(
                    "a library read panicked".to_owned(),
                ))),
            };
            // The caller may have stopped waiting; then nobody reads the answer.
            let _ = reply.send(outcome);
        });
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(work);
        }
        answer
    }

    /// Runs a read and waits for its answer. Blocking: never call it from an
    /// async runtime thread.
    fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, Error> {
        self.send(job)
            .blocking_recv()
            .unwrap_or(Err(Error::Database(db::Error::Closed)))
    }

    /// Runs a read and returns a future for its answer.
    fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> impl Future<Output = Result<T, Error>> + Send + 'static {
        let answer = self.send(job);
        async move {
            answer
                .await
                .unwrap_or(Err(Error::Database(db::Error::Closed)))
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Closing the queue lets the thread finish the jobs already queued and
        // return, which closes the connection; only then does the join finish.
        drop(self.jobs.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Opens `library.db` under the policy of V2-D31 (see the module doc). Blocking:
/// call it from the startup background thread, never from an async runtime.
pub fn open(layout: &Layout, now: SystemTime) -> Result<Library, Error> {
    open_with(layout, schema::MIGRATIONS, now)
}

fn open_with(
    layout: &Layout,
    migrations: &'static [Migration],
    now: SystemTime,
) -> Result<Library, Error> {
    refuse_on_async_runtime()?;
    let _ops = ops_lock();
    let supported = migrations.last().map_or(0, |migration| migration.version);
    let database = db::Database::new(layout.database.clone(), migrations, Synchronous::Full);
    let (writer, raised) = open_policy(layout, &database, supported, now, true)?;
    // The file is settled by now (migrated, checked or restored), so the read
    // connection opens onto the file the writer will keep.
    let connection = backup::open_read_only(&layout.database)
        .map_err(|source| Error::sqlite(&layout.database, source))?;
    let reader = Reader::spawn(connection).map_err(|source| Error::io(&layout.database, source))?;
    // A warning this open raised wins. Otherwise a degraded marker keeps its warning
    // on every start, until the marker is dismissed or cleared by a restore.
    let warning = raised.or_else(|| read_marker_warning(layout));
    Ok(Library {
        reader,
        writer,
        warning,
    })
}

/// The policy itself. `restore_allowed` is false on the retry after a restore,
/// so a file that is damaged again is set aside, not restored a second time. The
/// warning returned is one this open raised: a new problem, or the `Restored` of a
/// restore. A marker's warning is not raised here; [`open_with`] shows it.
fn open_policy(
    layout: &Layout,
    database: &db::Database,
    supported: u32,
    now: SystemTime,
    restore_allowed: bool,
) -> Result<(db::Writer, Option<LibraryWarning>), Error> {
    let path = layout.database.as_path();
    match inspect(path, supported)? {
        Inspection::Missing => {
            set_aside_sidecars(path, now)?;
            if restore_allowed {
                if let Some(set) = backup::newest_usable_set(layout, supported) {
                    return restore_and_reopen(
                        layout,
                        database,
                        supported,
                        now,
                        set,
                        "the file was missing".to_owned(),
                        None,
                    );
                }
            }
            Ok((spawn_writer(database)?, None))
        }
        Inspection::Empty => {
            // A zero-length file with a WAL beside it never got past creation. The
            // WAL goes aside with the file, so its frames are never applied to
            // whatever file is created next. A stale `-shm` is only an index and
            // cannot carry frames, so it does not count here.
            let aside = if sidecar(path, "-wal").exists() {
                move_database_aside(path, &format!("orphan-{}", backup::stamp(now)))?
            } else {
                None
            };
            if restore_allowed {
                if let Some(set) = backup::newest_usable_set(layout, supported) {
                    let moved = match aside {
                        Some(moved) => moved,
                        None => {
                            db::rename_corrupt(path).map_err(|source| Error::io(path, source))?
                        }
                    };
                    return restore_and_reopen(
                        layout,
                        database,
                        supported,
                        now,
                        set,
                        "the file was empty".to_owned(),
                        Some(moved),
                    );
                }
            }
            Ok((spawn_writer(database)?, None))
        }
        Inspection::Newer { found } => {
            let moved = db::rename_newer(path, found).map_err(|source| Error::io(path, source))?;
            let warning = LibraryWarning::Newer {
                found,
                supported,
                moved_to: moved,
            };
            tracing::warn!(?warning, "library.db was written by a newer build");
            write_marker(layout, &warning, now);
            Ok((spawn_writer(database)?, Some(warning)))
        }
        Inspection::Damaged { reason } => {
            let moved = db::rename_corrupt(path).map_err(|source| Error::io(path, source))?;
            tracing::warn!(%reason, moved = %moved.display(), "library.db is damaged");
            if restore_allowed {
                if let Some(set) = backup::newest_usable_set(layout, supported) {
                    return restore_and_reopen(
                        layout,
                        database,
                        supported,
                        now,
                        set,
                        reason,
                        Some(moved),
                    );
                }
            }
            let warning = LibraryWarning::Lost {
                reason,
                moved_to: Some(moved),
            };
            tracing::error!(
                ?warning,
                "no backup could be restored; the library starts empty"
            );
            write_marker(layout, &warning, now);
            Ok((spawn_writer(database)?, Some(warning)))
        }
        Inspection::Good { found } => {
            if (1..supported).contains(&found) {
                // Before a schema change, a copy of the file as it is (V2-D31). If
                // the copy cannot be made the change does not happen.
                backup::take_locked(layout, Reason::Migration, now)
                    .map_err(|error| Error::MigrationBackup(Box::new(error)))?;
            }
            Ok((spawn_writer(database)?, None))
        }
    }
}

/// Copies the newest usable backup over the file and opens the result. The marker
/// goes only when the copy predates it (see [`Protection::clears_on_restore`]), so
/// restoring a copy from the degraded era keeps the older copies protected. The
/// warning is `Restored` for that set, unless the reopen finds a new problem.
fn restore_and_reopen(
    layout: &Layout,
    database: &db::Database,
    supported: u32,
    now: SystemTime,
    set: backup::BackupSet,
    reason: String,
    moved_to: Option<PathBuf>,
) -> Result<(db::Writer, Option<LibraryWarning>), Error> {
    let backup_at = set.created_at.unwrap_or(UNIX_EPOCH);
    backup::copy_into_place(&set.path.join(backup::LIBRARY_FILE), &layout.database)?;
    if set
        .created_at
        .is_some_and(|created| retention_protection(layout).clears_on_restore(created))
    {
        clear_marker(layout);
    }
    let (writer, problem) = open_policy(layout, database, supported, now, false)?;
    let warning = problem.unwrap_or(LibraryWarning::Restored {
        reason,
        moved_to,
        set: set.name,
        backup_at,
    });
    tracing::warn!(?warning, "library.db was restored from a backup");
    Ok((writer, Some(warning)))
}

/// What the read-only look at the file found.
enum Inspection {
    Missing,
    Empty,
    Good { found: u32 },
    Newer { found: u32 },
    Damaged { reason: String },
}

/// Reads the file without writing to it. Only a SQLite error that means damage
/// becomes `Damaged`; a lock or a permission error stays an error, because
/// renaming the file would not fix it.
fn inspect(path: &Path, supported: u32) -> Result<Inspection, Error> {
    let length = match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Inspection::Missing),
        Err(error) => return Err(Error::io(path, error)),
    };
    if length == 0 {
        return Ok(Inspection::Empty);
    }
    let damage = |error: rusqlite::Error| -> Result<Inspection, Error> {
        if backup::is_damage(&error) {
            Ok(Inspection::Damaged {
                reason: error.to_string(),
            })
        } else {
            Err(Error::sqlite(path, error))
        }
    };
    let connection = match backup::open_read_only(path) {
        Ok(connection) => connection,
        Err(error) => return damage(error),
    };
    let version: i64 = match connection.pragma_query_value(None, "user_version", |row| row.get(0)) {
        Ok(version) => version,
        Err(error) => return damage(error),
    };
    let Ok(found) = u32::try_from(version) else {
        return Ok(Inspection::Damaged {
            reason: format!("schema version {version}"),
        });
    };
    if found > supported {
        return Ok(Inspection::Newer { found });
    }
    match backup::quick_check(&connection) {
        Ok(None) => Ok(Inspection::Good { found }),
        Ok(Some(problem)) => Ok(Inspection::Damaged { reason: problem }),
        Err(error) => damage(error),
    }
}

/// Starts the writer thread. Newer and damaged files were handled before this
/// call, so any other outcome means the file changed under us: nothing is moved.
fn spawn_writer(database: &db::Database) -> Result<db::Writer, Error> {
    match db::Writer::spawn(database.clone())? {
        OpenOutcome::Ready(writer) => Ok(writer),
        OpenOutcome::Newer { .. } | OpenOutcome::Corrupt { .. } => Err(Error::Changed),
    }
}

/// `-wal` and `-shm` files whose database file is gone are moved aside, so
/// SQLite can never apply them to whatever file comes next. Nothing is deleted.
fn set_aside_sidecars(path: &Path, now: SystemTime) -> Result<(), Error> {
    let suffix = format!("orphan-{}", backup::stamp(now));
    if let Some(moved) = move_database_aside(path, &suffix)? {
        tracing::warn!(moved = %moved.display(), "moved aside the sidecars of a missing library.db");
    }
    Ok(())
}

/// The marker file as far as it reads.
enum MarkerFile {
    Absent,
    Readable(Marker),
    Unreadable,
}

fn read_marker_file(layout: &Layout) -> MarkerFile {
    match fs::read(layout.marker()) {
        Ok(bytes) => match serde_json::from_slice::<Marker>(&bytes) {
            Ok(marker) if marker.version == MARKER_VERSION => MarkerFile::Readable(marker),
            _ => MarkerFile::Unreadable,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => MarkerFile::Absent,
        Err(_) => MarkerFile::Unreadable,
    }
}

/// What a marker that does not read says: the library is degraded, for a reason
/// that is not known.
fn unreadable_marker() -> LibraryWarning {
    LibraryWarning::Lost {
        reason: format!("{MARKER_FILE} cannot be read"),
        moved_to: None,
    }
}

/// The warning a degraded library still carries, read back from its marker.
/// A marker that does not read still marks the library degraded.
fn read_marker_warning(layout: &Layout) -> Option<LibraryWarning> {
    let marker = match read_marker_file(layout) {
        MarkerFile::Absent => return None,
        MarkerFile::Unreadable => return Some(unreadable_marker()),
        MarkerFile::Readable(marker) => marker,
    };
    Some(match marker.kind {
        MarkerKind::Newer {
            found,
            supported,
            moved_to,
        } => LibraryWarning::Newer {
            found,
            supported,
            moved_to: sibling(layout, &moved_to),
        },
        MarkerKind::Lost { reason, moved_to } => LibraryWarning::Lost {
            reason,
            moved_to: moved_to.map(|name| sibling(layout, &name)),
        },
    })
}

/// Records why the library is degraded, and when (`since`, which retention reads).
/// The file names only, so the record still resolves if the data folder is moved.
fn write_marker(layout: &Layout, warning: &LibraryWarning, now: SystemTime) {
    let kind = match warning {
        LibraryWarning::Newer {
            found,
            supported,
            moved_to,
        } => MarkerKind::Newer {
            found: *found,
            supported: *supported,
            moved_to: file_name(moved_to),
        },
        LibraryWarning::Lost { reason, moved_to } => MarkerKind::Lost {
            reason: reason.clone(),
            moved_to: moved_to.as_deref().map(file_name),
        },
        LibraryWarning::Restored { .. } => return,
    };
    let marker = Marker {
        version: MARKER_VERSION,
        since: backup::rfc3339(now),
        kind,
    };
    let written = serde_json::to_vec_pretty(&marker)
        .map_err(Error::from)
        .and_then(|bytes| atomic_write(&layout.marker(), &bytes));
    if let Err(error) = written {
        tracing::error!("could not record the library warning: {error}");
    }
}

/// Removes the marker once a copy that reads back is in place. A failure is
/// logged; the warning then comes back on the next start, which is safe.
fn clear_marker(layout: &Layout) {
    match fs::remove_file(layout.marker()) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!("could not clear {MARKER_FILE}: {error}"),
    }
}

/// What the marker holds back: the sets retention may not delete, and whether a
/// restore may clear the marker (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Protection {
    /// No marker: retention governs every set.
    Absent,
    /// Sets created before this time are kept, and do not count towards the quotas.
    Since(SystemTime),
    /// A marker that does not read: every set is kept while it stands.
    Unreadable,
}

impl Protection {
    /// Whether retention may count a set created at `created`, and delete it.
    pub(super) fn may_delete(self, created: SystemTime) -> bool {
        match self {
            Protection::Absent => true,
            Protection::Since(since) => created >= since,
            Protection::Unreadable => false,
        }
    }

    /// Whether restoring a set created at `restored` clears the marker. Only a set
    /// from before `since` does: a copy from the degraded era leaves the marker
    /// standing, and a marker that does not read never clears on restore.
    pub(super) fn clears_on_restore(self, restored: SystemTime) -> bool {
        match self {
            Protection::Absent => true,
            Protection::Since(since) => restored < since,
            Protection::Unreadable => false,
        }
    }
}

/// The protection the marker gives, read when retention runs or a restore clears
/// the marker. A marker whose
/// `since` does not read protects everything, as an unreadable marker does.
pub(super) fn retention_protection(layout: &Layout) -> Protection {
    match read_marker_file(layout) {
        MarkerFile::Absent => Protection::Absent,
        MarkerFile::Unreadable => Protection::Unreadable,
        MarkerFile::Readable(marker) => match backup::parse_rfc3339(&marker.since) {
            Some(since) => Protection::Since(since),
            None => Protection::Unreadable,
        },
    }
}

/// Accepts the empty start after a `Newer` or `Lost` open: removes the marker, so
/// the warning stops coming back and the sets from before it age out by the normal
/// rule. A library that is open now keeps its warning until the next start.
pub fn dismiss_warning(layout: &Layout) -> Result<(), Error> {
    let _ops = ops_lock();
    let marker = layout.marker();
    match fs::remove_file(&marker) {
        Ok(()) => {
            tracing::info!("the library warning was dismissed");
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::io(&marker, error)),
    }
}

const MARKER_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    version: u32,
    since: String,
    #[serde(flatten)]
    kind: MarkerKind,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MarkerKind {
    Newer {
        found: u32,
        supported: u32,
        moved_to: String,
    },
    Lost {
        reason: String,
        moved_to: Option<String>,
    },
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn sibling(layout: &Layout, name: &str) -> PathBuf {
    layout.database.with_file_name(name)
}

/// Writes `path` whole through `<path>.tmp` and renames it over the old copy.
/// Only the marker is ever rewritten this way.
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let staged = with_suffix(path, ".tmp");
    let _ = fs::remove_file(&staged);
    backup::write_synced(&staged, bytes)?;
    fs::rename(&staged, path).map_err(|source| Error::io(path, source))
}

/// The one database file's sidecars: SQLite's `-wal` and `-shm`.
const SIDECARS: [&str; 3] = ["", "-wal", "-shm"];

/// Moves a file and its sidecars to `to`, as one unit. A sidecar that fails to
/// move puts the rest back. Never overwrites: a target that exists is an error.
pub(super) fn move_with_sidecars(from: &Path, to: &Path) -> io::Result<()> {
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for suffix in SIDECARS {
        let source = sidecar(from, suffix);
        if !source.exists() {
            continue;
        }
        let destination = sidecar(to, suffix);
        let result = if destination.exists() {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", destination.display()),
            ))
        } else {
            fs::rename(&source, &destination)
        };
        if let Err(error) = result {
            for (back_from, back_to) in moved.iter().rev() {
                let _ = fs::rename(back_to, back_from);
            }
            return Err(error);
        }
        moved.push((source, destination));
    }
    Ok(())
}

/// Moves a file and its sidecars aside as `<name>.<suffix>`, with `-2`, `-3`…
/// added while that name is taken. Returns the new base path, or `None` when
/// nothing was there. Nothing is deleted.
pub(super) fn move_database_aside(path: &Path, suffix: &str) -> Result<Option<PathBuf>, Error> {
    let present = |base: &Path| SIDECARS.iter().any(|part| sidecar(base, part).exists());
    if !present(path) {
        return Ok(None);
    }
    let mut target = with_suffix(path, &format!(".{suffix}"));
    let mut counter = 2_u32;
    while present(&target) {
        target = with_suffix(path, &format!(".{suffix}-{counter}"));
        counter += 1;
    }
    move_with_sidecars(path, &target).map_err(|source| Error::io(path, source))?;
    Ok(Some(target))
}

/// `<path>-wal`, `<path>-shm` and the like.
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The file name with `suffix` appended, in the same folder.
pub(super) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The operations that write backup folders or the library file run one at a
/// time. A poisoned lock is taken anyway: each step re-reads the folder it
/// needs.
pub(super) fn ops_lock() -> MutexGuard<'static, ()> {
    static OPS: Mutex<()> = Mutex::new(());
    OPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Refuses to run on a thread that belongs to an async runtime (V2-D23).
pub(super) fn refuse_on_async_runtime() -> Result<(), Error> {
    if tokio::runtime::Handle::try_current().is_ok() {
        Err(Error::OnAsyncRuntime)
    } else {
        Ok(())
    }
}

/// The degraded marker's file name, beside `library.db`.
pub(crate) const DEGRADED_MARKER_FILE: &str = MARKER_FILE;

/// Whether `name` reads as a backup set's folder name (`<stamp>-<reason>`).
pub(crate) fn is_set_name(name: &str) -> bool {
    backup::parse_set_name(name).is_some()
}

/// Whether the set folder at `path` is one a restore would accept
/// (`restore::check_set`): its name and manifest read, every file the manifest
/// lists matches it, and the library copy passes `quick_check` with a schema
/// this build reads. The release build's first run (`migrate.rs`) checks its
/// copy of a preview set with this before adopting it.
pub(crate) fn check_set_folder(path: &Path) -> Result<(), String> {
    let set = backup::read_set(path).ok_or_else(|| "the name is not a backup set's".to_owned())?;
    restore::check_set(&set)
}

/// The real layout: `library.db` beside `session.json`, `backups/` in the data
/// root, and the four state files a set copies (V2-D31). Only the startup
/// wiring calls this; everything else takes a [`Layout`] as a parameter.
pub fn app_layout() -> Option<Layout> {
    Some(Layout {
        database: config::library_path()?,
        backups: config::backups_dir()?,
        protected: vec![
            ProtectedFile {
                name: "history.jsonl",
                path: history::history_path()?,
            },
            ProtectedFile {
                name: "track_flags.json",
                path: track_flags::track_flags_path()?,
            },
            ProtectedFile {
                name: "session.json",
                path: session::session_path()?,
            },
            ProtectedFile {
                name: "config.toml",
                path: config::config_path()?,
            },
            // The queue of a signed-out account (BK-D6).
            ProtectedFile {
                name: "session.parked.json",
                path: session::parked_path()?,
            },
        ],
    })
}

/// Opens `library.db` (V2-D31). It runs first on the startup background thread,
/// ahead of the cache sweep, and never on the path to the first frame. Until it
/// returns, `AppState` says the library is not ready; a failed open is recorded
/// there and nothing is written. The daily set is [`daily_at_startup`], which runs
/// last.
pub fn open_at_startup(state: &AppState) {
    let local = state.sources.local();
    let Some(layout) = app_layout() else {
        tracing::warn!("library.db is unavailable: no data directory");
        publish_failure(state, local.as_deref(), "no data directory".to_owned());
        return;
    };
    let opened = open(&layout, SystemTime::now());
    match &opened {
        Ok(library) => {
            match library.counts() {
                Ok(counts) => tracing::info!(
                    path = %library.path().display(),
                    favorites = counts.favorites,
                    playlists = counts.playlists,
                    playlist_entries = counts.playlist_entries,
                    "library.db is open"
                ),
                Err(error) => tracing::warn!("library.db is open but its counts failed: {error}"),
            }
            if let Some(warning) = library.warning() {
                tracing::warn!(?warning, "library.db is open with a warning");
            }
        }
        Err(error) => tracing::error!("library.db could not be opened: {error}"),
    }
    publish_open(state, local.as_deref(), opened);
}

/// Makes an open result the app's library (V2-D23). The `Library` goes into
/// `AppState`, and Local's favorites hold a weak handle to it: `AppState` owns the
/// strong one, so a restore that drops it leaves the favorites answering that the
/// library is closed. A failed open is recorded for both (see [`publish_failure`]).
pub(crate) fn publish_open(
    state: &AppState,
    local: Option<&crate::sources::local::LocalSource>,
    opened: Result<Library, Error>,
) {
    match opened {
        Ok(library) => {
            let library = Arc::new(library);
            if let Some(local) = local {
                local.attach_library(Arc::downgrade(&library));
            }
            state.set_library(LibraryStatus::Open(library));
        }
        Err(error) => publish_failure(state, local, error.to_string()),
    }
}

/// Records why `library.db` could not be opened, for `AppState` and for Local's
/// favorites, which answer with the reason.
pub(crate) fn publish_failure(
    state: &AppState,
    local: Option<&crate::sources::local::LocalSource>,
    message: String,
) {
    if let Some(local) = local {
        local.fail_library(message.clone());
    }
    state.set_library(LibraryStatus::Failed(message));
}

/// `at` as the RFC 3339 UTC text the manifests and the notices use.
pub(crate) fn rfc3339_utc(at: SystemTime) -> String {
    backup::rfc3339(at)
}

/// The daily set (V2-D31), run last on the startup background thread: after the
/// startup marks, since a set copies the whole library and quick-checks every set
/// that retention reads. Only an open library is copied; after a failed open
/// nothing is known about the file. Errors are logged, never raised.
pub fn daily_at_startup(state: &AppState) {
    if state.library().is_err() {
        return;
    }
    let Some(layout) = app_layout() else {
        tracing::warn!("the daily library backup skipped: no data directory");
        return;
    };
    // Playlists past their 30 days in Recently deleted go first (BK-D18), so the set
    // taken next no longer carries them.
    if let Ok(library) = state.library() {
        match playlists::purge_deleted(&library, SystemTime::now()) {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "deleted playlists past their 30 days removed"),
            Err(error) => tracing::warn!("Recently deleted could not be cleared: {error}"),
        }
    }
    if let Err(error) = backup::run_daily(&layout, SystemTime::now()) {
        tracing::warn!("the daily library backup failed: {error}");
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use oxitide_local::db::rusqlite::{Connection, OpenFlags};

    use super::{Layout, Library, ProtectedFile};

    /// The fixed clock of the tests: 2027-01-15T08:00:00Z.
    pub const T0_SECS: u64 = 1_800_000_000;

    /// `n` days after the fixed clock.
    pub fn day(n: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(T0_SECS + n * 86_400)
    }

    /// A temporary folder laid out like the app's data root, removed on drop.
    pub struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        pub fn new(tag: &str) -> Self {
            let root = crate::test_dirs::scratch_path(&format!("library-{tag}"));
            std::fs::create_dir_all(root.join("config")).expect("temp config folder");
            std::fs::create_dir_all(root.join("cache")).expect("temp cache folder");
            Self { root }
        }

        pub fn root(&self) -> &Path {
            &self.root
        }

        pub fn config(&self) -> PathBuf {
            self.root.join("config")
        }

        pub fn layout(&self) -> Layout {
            let config = self.config();
            Layout {
                database: config.join("library.db"),
                backups: self.root.join("backups"),
                protected: vec![
                    ProtectedFile {
                        name: "history.jsonl",
                        path: config.join("history.jsonl"),
                    },
                    ProtectedFile {
                        name: "track_flags.json",
                        path: self.root.join("cache").join("track_flags.json"),
                    },
                    ProtectedFile {
                        name: "session.json",
                        path: config.join("session.json"),
                    },
                    ProtectedFile {
                        name: "config.toml",
                        path: config.join("config.toml"),
                    },
                    ProtectedFile {
                        name: "session.parked.json",
                        path: config.join("session.parked.json"),
                    },
                ],
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Adds one track favorite through the library's writer.
    pub fn add_favorite(library: &Library, reference: &str) {
        let reference = reference.to_owned();
        library
            .writer
            .submit(move |connection| {
                connection.execute(
                    "INSERT INTO favorites (kind, ref, added_at) VALUES ('track', ?1, 0)",
                    [reference],
                )?;
                Ok(())
            })
            .expect("insert a favorite");
    }

    /// The track favorites in a file, read on its own read-only connection.
    pub fn favorites_in(path: &Path) -> Vec<String> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("open the library read-only");
        let mut statement = connection
            .prepare("SELECT ref FROM favorites ORDER BY ref")
            .expect("prepare");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query");
        rows.map(|row| row.expect("row")).collect()
    }

    /// The bytes of a file, or `None` when it is absent.
    pub fn bytes_of(path: &Path) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }

    /// A library at the fixed clock with three favorites and a playlist of two
    /// entries. The caller drops it.
    pub fn library_with_playlist(layout: &Layout) -> Library {
        let library = super::open(layout, day(0)).expect("open");
        add_favorite(&library, "local:aaaa");
        add_favorite(&library, "local:bbbb");
        add_favorite(&library, "local:cccc");
        library
            .writer
            .submit(|connection| {
                connection.execute(
                    "INSERT INTO playlists (id, name, created_at, updated_at) \
                     VALUES ('oxitide:1', 'Mix', 0, 0)",
                    [],
                )?;
                connection.execute(
                    "INSERT INTO playlist_entries (playlist_id, position, track_ref, snapshot, added_at) \
                     VALUES ('oxitide:1', 0, 'local:aaaa', '{}', 0), \
                            ('oxitide:1', 1, 'local:bbbb', '{}', 0)",
                    [],
                )?;
                Ok(())
            })
            .expect("playlist rows");
        library
    }

    /// Puts a file written by a newer build where the library is. The next open
    /// moves it aside, starts empty and writes the marker.
    pub fn replace_library_with_a_newer_file(layout: &Layout) {
        std::fs::remove_file(&layout.database).expect("the library file");
        let connection = Connection::open(&layout.database).expect("create the newer file");
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .expect("wal");
        connection
            .pragma_update(None, "user_version", newer_version())
            .expect("version");
    }

    /// A schema version this build has not heard of.
    pub fn newer_version() -> u32 {
        super::schema::supported_version() + 1
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::testing::{
        add_favorite, bytes_of, day, favorites_in, library_with_playlist, newer_version,
        replace_library_with_a_newer_file, Scratch,
    };
    use super::*;

    /// This build's schema followed by one more step, which a later build would add.
    const NEXT_MIGRATIONS: &[Migration] = &[
        Migration {
            version: 1,
            sql: schema::V1,
        },
        Migration {
            version: 2,
            sql: schema::V2,
        },
        Migration {
            version: 3,
            sql: schema::V3,
        },
        Migration {
            version: 4,
            sql: "ALTER TABLE favorites ADD COLUMN note TEXT;",
        },
    ];

    /// The schema as build 1 wrote it: version 1 only.
    const BUILD_ONE: &[Migration] = &[Migration {
        version: 1,
        sql: schema::V1,
    }];

    fn write_some(layout: &Layout) {
        let library = open(layout, day(0)).expect("open");
        add_favorite(&library, "local:aaaa");
        add_favorite(&library, "local:bbbb");
    }

    fn file_names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn a_fresh_library_is_created_at_the_current_schema_and_reopens() {
        let scratch = Scratch::new("fresh");
        let layout = scratch.layout();
        let library = open(&layout, day(0)).expect("open a missing file");
        assert!(library.warning().is_none());
        assert_eq!(library.path(), layout.database.as_path());
        drop(library);

        let connection = rusqlite::Connection::open(&layout.database).expect("open");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, i64::from(schema::supported_version()));
        let mut tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .map(|row| row.expect("row"))
            .collect();
        tables.retain(|name| !name.starts_with("sqlite_"));
        assert_eq!(
            tables,
            [
                "favorites",
                "playlist_entries",
                "playlists",
                "tag_health_ignores"
            ]
        );
        drop(connection);

        let reopened = open(&layout, day(0)).expect("reopen");
        assert!(reopened.warning().is_none());
        assert_eq!(
            reopened.counts().expect("counts"),
            Counts::default(),
            "a new library is empty"
        );
        assert!(
            backup::list_sets(&layout).is_empty(),
            "a fresh file takes no migration set"
        );
    }

    #[test]
    fn a_rows_survive_a_reopen() {
        let scratch = Scratch::new("reopen");
        let layout = scratch.layout();
        write_some(&layout);
        assert_eq!(favorites_in(&layout.database), ["local:aaaa", "local:bbbb"]);
    }

    #[test]
    fn an_older_schema_is_backed_up_before_it_is_migrated() {
        let scratch = Scratch::new("migrate");
        let layout = scratch.layout();
        write_some(&layout);

        let migrated = open_with(&layout, NEXT_MIGRATIONS, day(1)).expect("migrate");
        assert!(migrated.warning().is_none());
        drop(migrated);

        let sets = backup::list_sets(&layout);
        assert_eq!(sets.len(), 1, "one migration set: {sets:?}");
        assert_eq!(sets[0].reason, Some(Reason::Migration));
        let manifest = sets[0].manifest.as_ref().expect("manifest");
        assert_eq!(
            manifest.schema_version,
            schema::supported_version(),
            "the set holds the old schema"
        );
        assert_eq!(manifest.counts.favorites, 2);
        assert_eq!(favorites_in(&sets[0].path.join("library.db")).len(), 2);

        let connection = rusqlite::Connection::open(&layout.database).expect("open");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(
            version,
            i64::from(schema::supported_version() + 1),
            "the live file migrated"
        );
    }

    /// Build 1's `library.db` has the ignores table under its first names. This build
    /// migrates it in place after a backup, keeps its rows, and the new names work.
    #[test]
    fn a_version_one_library_gains_the_tag_health_columns_after_a_backup() {
        let scratch = Scratch::new("migrate-ignores");
        let layout = scratch.layout();
        {
            let library = open_with(&layout, BUILD_ONE, day(0)).expect("build 1 opens it");
            add_favorite(&library, "local:aaaa");
        }
        {
            let connection = rusqlite::Connection::open(&layout.database).expect("open");
            connection
                .execute(
                    "INSERT INTO tag_health_ignores (album_ref, issue, created_at) \
                     VALUES ('local:balbum', 'missing_cover', 7)",
                    [],
                )
                .expect("an old-style row");
            let version: i64 = connection
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .expect("version");
            assert_eq!(version, 1);
        }

        let library = open(&layout, day(1)).expect("migrate");
        assert!(library.warning().is_none());
        let sets = backup::list_sets(&layout);
        assert_eq!(sets.len(), 1, "one migration set: {sets:?}");
        assert_eq!(sets[0].reason, Some(Reason::Migration));
        assert_eq!(
            sets[0].manifest.as_ref().expect("manifest").schema_version,
            1
        );
        drop(library);

        let connection = rusqlite::Connection::open(&layout.database).expect("open");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, i64::from(schema::supported_version()));
        let row: (String, String, i64) = connection
            .query_row(
                "SELECT subject, kind, created_at FROM tag_health_ignores",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("the row survived under the new names");
        assert_eq!(
            row,
            ("local:balbum".to_owned(), "missing_cover".to_owned(), 7)
        );
        // The primary key follows the rename: the same pair twice is refused.
        assert!(connection
            .execute(
                "INSERT INTO tag_health_ignores (subject, kind, created_at) \
                 VALUES ('local:balbum', 'missing_cover', 8)",
                [],
            )
            .is_err());
        assert_eq!(favorites_in(&layout.database), ["local:aaaa"]);
    }

    #[test]
    fn a_failed_migration_backup_leaves_the_file_unmigrated() {
        let scratch = Scratch::new("migrate-fail");
        let mut layout = scratch.layout();
        write_some(&layout);
        let before = bytes_of(&layout.database).expect("file");
        // A protected path that is a folder makes every set fail to build.
        layout.protected.push(ProtectedFile {
            name: "session.json",
            path: scratch.root().to_path_buf(),
        });

        let error = open_with(&layout, NEXT_MIGRATIONS, day(1)).expect_err("must refuse");
        assert!(matches!(error, Error::MigrationBackup(_)), "{error:?}");
        assert_eq!(
            bytes_of(&layout.database),
            Some(before),
            "the file is untouched"
        );
        assert!(backup::list_sets(&layout).is_empty(), "no half set");
    }

    #[test]
    fn a_newer_file_is_moved_aside_byte_for_byte_and_the_library_starts_empty() {
        let scratch = Scratch::new("newer");
        let layout = scratch.layout();
        {
            let connection = rusqlite::Connection::open(&layout.database).expect("create");
            connection
                .pragma_update(None, "journal_mode", "WAL")
                .expect("wal");
            connection
                .execute_batch("CREATE TABLE future (x INTEGER);")
                .expect("table");
            connection
                .pragma_update(None, "user_version", newer_version())
                .expect("version");
        }
        let original = bytes_of(&layout.database).expect("bytes");

        let library = open(&layout, day(0)).expect("open");
        let moved = config_dir_file(&layout, &format!("library.db.newer-v{}", newer_version()));
        assert_eq!(bytes_of(&moved), Some(original), "moved aside, unchanged");
        assert!(
            matches!(
                library.warning(),
                Some(LibraryWarning::Newer { found, supported, .. })
                    if *found == newer_version() && *supported == schema::supported_version()
            ),
            "{:?}",
            library.warning()
        );
        assert_eq!(library.counts().expect("counts"), Counts::default());
        assert!(layout.marker().exists(), "the marker records the warning");
        drop(library);

        let again = open(&layout, day(0)).expect("reopen");
        assert!(
            matches!(again.warning(), Some(LibraryWarning::Newer { .. })),
            "the warning comes back from the marker: {:?}",
            again.warning()
        );
    }

    #[test]
    fn garbage_without_a_backup_is_moved_aside_and_the_library_is_lost() {
        let scratch = Scratch::new("garbage");
        let layout = scratch.layout();
        let garbage = vec![0x5a_u8; 8_192];
        std::fs::write(&layout.database, &garbage).expect("write");

        let library = open(&layout, day(0)).expect("open");
        let moved = match library.warning() {
            Some(LibraryWarning::Lost {
                moved_to: Some(moved),
                ..
            }) => moved.clone(),
            other => panic!("expected Lost, got {other:?}"),
        };
        assert!(moved
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("library.db.corrupt-")));
        assert_eq!(bytes_of(&moved), Some(garbage), "kept byte for byte");
        assert_eq!(library.counts().expect("counts"), Counts::default());
    }

    #[test]
    fn a_lost_start_still_takes_its_daily_set() {
        let scratch = Scratch::new("lost-daily");
        let layout = scratch.layout();
        std::fs::write(&layout.database, vec![0x5a_u8; 8_192]).expect("garbage");
        let library = open(&layout, day(0)).expect("open");
        assert!(matches!(
            library.warning(),
            Some(LibraryWarning::Lost { .. })
        ));
        drop(library);

        let set = backup::run_daily(&layout, day(0))
            .expect("daily")
            .expect("the empty library is copied like any other");
        assert_eq!(set.reason, Some(Reason::Daily));
        assert!(
            layout.marker().exists(),
            "the warning stays until it is dismissed or restored"
        );
    }

    #[test]
    fn a_truncated_file_is_restored_from_the_newest_good_backup() {
        let scratch = Scratch::new("truncated");
        let layout = scratch.layout();
        write_some(&layout);
        backup::take_set(&layout, Reason::Daily, day(0)).expect("the first set");
        {
            let library = open(&layout, day(1)).expect("open");
            add_favorite(&library, "local:cccc");
        }
        let newest = backup::take_set(&layout, Reason::Daily, day(1)).expect("the newest set");

        let bytes = bytes_of(&layout.database).expect("bytes");
        std::fs::write(&layout.database, &bytes[..bytes.len() / 2]).expect("truncate");
        let damaged = bytes_of(&layout.database).expect("bytes");

        let library = open(&layout, day(2)).expect("open");
        let (moved, set) = match library.warning() {
            Some(LibraryWarning::Restored {
                moved_to: Some(moved),
                set,
                ..
            }) => (moved.clone(), set.clone()),
            other => panic!("expected Restored, got {other:?}"),
        };
        assert_eq!(set, newest.name, "the newest set whose copy reads");
        assert_eq!(bytes_of(&moved), Some(damaged), "the damaged file is kept");
        assert_eq!(
            favorites_in(&layout.database),
            ["local:aaaa", "local:bbbb", "local:cccc"]
        );
        assert!(
            !layout.marker().exists(),
            "a restored library is current and leaves no marker"
        );
    }

    #[test]
    fn a_backup_whose_copy_fails_quick_check_is_skipped_for_an_older_one() {
        let scratch = Scratch::new("skip-bad");
        let layout = scratch.layout();
        write_some(&layout);
        let older = backup::take_set(&layout, Reason::Daily, day(0)).expect("older");
        add_favorite(&open(&layout, day(1)).expect("open"), "local:cccc");
        let newer = backup::take_set(&layout, Reason::Daily, day(1)).expect("newer");
        std::fs::write(newer.path.join("library.db"), vec![0_u8; 4_096]).expect("damage the copy");

        std::fs::write(&layout.database, b"not a database at all, just text").expect("damage");
        let library = open(&layout, day(2)).expect("open");
        match library.warning() {
            Some(LibraryWarning::Restored { set, .. }) => assert_eq!(set, &older.name),
            other => panic!("expected Restored from the older set, got {other:?}"),
        }
        assert_eq!(favorites_in(&layout.database), ["local:aaaa", "local:bbbb"]);
    }

    #[test]
    fn an_automatic_restore_from_after_since_keeps_the_marker_and_the_older_sets() {
        let scratch = Scratch::new("auto-after");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        // One more daily set than the quota, all from before the library degrades.
        let mut older = Vec::new();
        for when in 0..8 {
            older.push(
                backup::create_set_locked(&layout, Reason::Daily, day(when))
                    .expect("a set")
                    .name,
            );
        }
        replace_library_with_a_newer_file(&layout);
        drop(open(&layout, day(8)).expect("the degraded start"));
        // A daily copy of the degraded library, and then the library is damaged.
        let after = backup::run_daily(&layout, day(9))
            .expect("daily")
            .expect("due");
        std::fs::write(&layout.database, b"garbage: not a database").expect("damage");

        let library = open(&layout, day(10)).expect("the automatic restore");
        match library.warning() {
            Some(LibraryWarning::Restored { set, .. }) => assert_eq!(set, &after.name),
            other => panic!("expected Restored from the copy after `since`, got {other:?}"),
        }
        assert!(
            layout.marker().exists(),
            "a copy from after `since` keeps the marker"
        );
        drop(library);

        // The marker's own warning comes back on the next start.
        let next = open(&layout, day(11)).expect("the next start");
        assert!(
            matches!(next.warning(), Some(LibraryWarning::Newer { .. })),
            "{:?}",
            next.warning()
        );
        drop(next);

        // A daily set after that prunes, and the copy from before `since` beyond the
        // quota survives it.
        backup::run_daily(&layout, day(12))
            .expect("daily")
            .expect("due");
        let kept: Vec<String> = backup::list_sets(&layout)
            .into_iter()
            .map(|set| set.name)
            .collect();
        assert!(
            kept.contains(&older[0]),
            "{} predates `since` and is kept",
            older[0]
        );
    }

    #[test]
    fn an_automatic_restore_from_before_since_clears_the_marker() {
        let scratch = Scratch::new("auto-before");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        let before = backup::create_set_locked(&layout, Reason::Daily, day(0)).expect("a set");
        replace_library_with_a_newer_file(&layout);
        drop(open(&layout, day(1)).expect("the degraded start"));
        std::fs::write(&layout.database, b"garbage: not a database").expect("damage");

        let library = open(&layout, day(2)).expect("the automatic restore");
        match library.warning() {
            Some(LibraryWarning::Restored { set, .. }) => assert_eq!(set, &before.name),
            other => panic!("expected Restored from the copy before `since`, got {other:?}"),
        }
        assert!(
            !layout.marker().exists(),
            "a copy from before `since` clears the marker"
        );
        assert_eq!(
            favorites_in(&layout.database),
            ["local:aaaa", "local:bbbb", "local:cccc"]
        );
    }

    #[test]
    fn a_page_damaged_under_quick_check_is_moved_aside_and_restored() {
        let scratch = Scratch::new("quick-check");
        let layout = scratch.layout();
        {
            let library = open(&layout, day(0)).expect("open");
            for index in 0..300 {
                add_favorite(
                    &library,
                    &format!("local:track-{index:04}-{}", "x".repeat(120)),
                );
            }
        }
        backup::take_set(&layout, Reason::Daily, day(0)).expect("a set");

        let mut bytes = bytes_of(&layout.database).expect("bytes");
        let pages = bytes.len() / 4_096;
        assert!(pages >= 4, "the test needs several pages, got {pages}");
        for page in 2..pages - 1 {
            bytes[page * 4_096..(page + 1) * 4_096].fill(0);
        }
        std::fs::write(&layout.database, &bytes).expect("damage");
        let damaged = bytes_of(&layout.database).expect("bytes");

        let library = open(&layout, day(1)).expect("open");
        let moved = match library.warning() {
            Some(LibraryWarning::Restored {
                moved_to: Some(moved),
                ..
            }) => moved.clone(),
            other => panic!("expected Restored, got {other:?}"),
        };
        assert_eq!(bytes_of(&moved), Some(damaged));
        assert_eq!(favorites_in(&layout.database).len(), 300);
    }

    #[test]
    fn a_missing_file_is_restored_only_when_a_backup_exists() {
        let scratch = Scratch::new("missing");
        let layout = scratch.layout();
        let fresh = open(&layout, day(0)).expect("no file, no backup");
        assert!(fresh.warning().is_none());
        drop(fresh);
        std::fs::remove_file(&layout.database).expect("remove");

        add_favorite(&open(&layout, day(0)).expect("open"), "local:aaaa");
        backup::take_set(&layout, Reason::Daily, day(0)).expect("set");
        std::fs::remove_file(&layout.database).expect("remove again");

        let library = open(&layout, day(1)).expect("restore");
        assert!(
            matches!(
                library.warning(),
                Some(LibraryWarning::Restored { moved_to: None, .. })
            ),
            "{:?}",
            library.warning()
        );
        assert_eq!(favorites_in(&layout.database), ["local:aaaa"]);
    }

    #[test]
    fn an_empty_file_is_damage_only_when_a_backup_exists() {
        let scratch = Scratch::new("empty");
        let layout = scratch.layout();
        std::fs::write(&layout.database, b"").expect("empty file");
        let library = open(&layout, day(0)).expect("an empty file with no backup");
        assert!(library.warning().is_none(), "nothing to lose yet");
        drop(library);

        backup::take_set(&layout, Reason::Daily, day(0)).expect("set");
        std::fs::write(&layout.database, b"").expect("empty again");
        let library = open(&layout, day(1)).expect("restore over an empty file");
        assert!(
            matches!(
                library.warning(),
                Some(LibraryWarning::Restored {
                    moved_to: Some(_),
                    ..
                })
            ),
            "{:?}",
            library.warning()
        );
    }

    #[test]
    fn a_wal_sidecar_of_a_missing_file_is_moved_aside_not_applied() {
        let scratch = Scratch::new("orphan");
        let layout = scratch.layout();
        let stale = PathBuf::from(format!("{}-wal", layout.database.display()));
        std::fs::write(&stale, b"stale frames").expect("sidecar");

        let library = open(&layout, day(0)).expect("open");
        assert!(library.warning().is_none());
        drop(library);
        // The fresh library has its own WAL now; the stale one is kept, unapplied.
        let moved = file_names(&scratch.config())
            .into_iter()
            .find(|name| name.starts_with("library.db.orphan-") && name.ends_with("-wal"))
            .unwrap_or_else(|| panic!("moved aside: {:?}", file_names(&scratch.config())));
        assert_eq!(
            bytes_of(&scratch.config().join(moved)),
            Some(b"stale frames".to_vec()),
            "kept byte for byte"
        );
        assert_eq!(favorites_in(&layout.database), Vec::<String>::new());
    }

    #[test]
    fn the_library_is_refused_on_an_async_runtime_thread_and_opens_elsewhere() {
        let scratch = Scratch::new("runtime");
        let layout = scratch.layout();
        let on_runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(async { open(&layout, day(0)).map(|_| ()) });
        assert!(
            matches!(on_runtime, Err(Error::OnAsyncRuntime)),
            "{on_runtime:?}"
        );
        assert!(!layout.database.exists(), "nothing was created");

        let elsewhere = std::thread::spawn({
            let layout = layout.clone();
            move || open(&layout, day(0)).map(|library| library.path().to_path_buf())
        })
        .join()
        .expect("thread");
        assert_eq!(elsewhere.expect("open"), layout.database);
    }

    #[test]
    fn the_marker_round_trips_through_its_file() {
        let scratch = Scratch::new("marker");
        let layout = scratch.layout();
        let warning = LibraryWarning::Lost {
            reason: "garbage".to_owned(),
            moved_to: Some(layout.database.with_file_name("library.db.corrupt-x")),
        };
        write_marker(&layout, &warning, day(0));
        assert_eq!(read_marker_warning(&layout), Some(warning));
        clear_marker(&layout);
        assert_eq!(read_marker_warning(&layout), None);
    }

    /// A file next to the layout's database, by name.
    fn config_dir_file(layout: &Layout, name: &str) -> PathBuf {
        layout.database.with_file_name(name)
    }

    #[test]
    fn an_empty_file_with_a_wal_beside_it_is_set_aside_with_its_wal() {
        let scratch = Scratch::new("empty-wal");
        let layout = scratch.layout();
        std::fs::write(&layout.database, b"").expect("empty file");
        std::fs::write(sidecar(&layout.database, "-wal"), b"stale frames").expect("wal");

        let library = open(&layout, day(0)).expect("open");
        assert!(
            library.warning().is_none(),
            "nothing was lost: the file was empty"
        );
        drop(library);
        let names = file_names(&scratch.config());
        let wal = names
            .iter()
            .find(|name| name.starts_with("library.db.orphan-") && name.ends_with("-wal"))
            .unwrap_or_else(|| panic!("the WAL was set aside: {names:?}"));
        assert_eq!(
            bytes_of(&scratch.config().join(wal)),
            Some(b"stale frames".to_vec())
        );
    }

    #[test]
    fn a_database_moves_with_its_sidecars_and_never_over_an_existing_file() {
        let scratch = Scratch::new("sidecars");
        let path = scratch.config().join("x.db");
        for (suffix, bytes) in [("", &b"main"[..]), ("-wal", b"wal"), ("-shm", b"shm")] {
            std::fs::write(sidecar(&path, suffix), bytes).expect("write");
        }

        let moved = move_database_aside(&path, "replaced-20270115T080000Z")
            .expect("move")
            .expect("something moved");
        assert_eq!(
            moved,
            scratch.config().join("x.db.replaced-20270115T080000Z")
        );
        for (suffix, bytes) in [("", &b"main"[..]), ("-wal", b"wal"), ("-shm", b"shm")] {
            assert_eq!(
                bytes_of(&sidecar(&moved, suffix)),
                Some(bytes.to_vec()),
                "{suffix}"
            );
            assert!(!sidecar(&path, suffix).exists(), "{suffix} left its name");
        }

        // The same suffix again takes a counter instead of replacing the first.
        std::fs::write(&path, b"again").expect("write");
        let second = move_database_aside(&path, "replaced-20270115T080000Z")
            .expect("move")
            .expect("moved");
        assert_eq!(
            second,
            scratch.config().join("x.db.replaced-20270115T080000Z-2")
        );
        assert_eq!(
            bytes_of(&moved),
            Some(b"main".to_vec()),
            "the first is intact"
        );
        assert_eq!(bytes_of(&second), Some(b"again".to_vec()));

        assert!(
            move_database_aside(&path, "replaced-x")
                .expect("nothing to move")
                .is_none(),
            "a path with nothing beside it moves nothing"
        );
    }

    /// How long a test waits for another thread before it counts as stuck.
    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_read_returns_while_a_write_is_held_in_its_job() {
        let scratch = Scratch::new("read-behind-write");
        let layout = scratch.layout();
        let library = open(&layout, day(0)).expect("open");
        add_favorite(&library, "local:aaaa");

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (counted_tx, counted_rx) = mpsc::channel();
        let outcome = std::thread::scope(|scope| {
            let write = scope.spawn(|| {
                library.writer.submit(move |_| {
                    entered_tx.send(()).expect("the test is listening");
                    release_rx.recv().expect("the test releases the writer");
                    Ok(())
                })
            });
            entered_rx
                .recv_timeout(WAIT)
                .expect("the writer is inside its job");
            scope.spawn(|| {
                counted_tx
                    .send(library.counts())
                    .expect("the test is listening");
            });
            let counted = counted_rx.recv_timeout(WAIT);
            // Release the writer whatever the read did, so a failure cannot hang the scope.
            release_tx.send(()).expect("the writer is waiting");
            write
                .join()
                .expect("the writer thread")
                .expect("the write finished");
            counted
        });
        let counts = outcome
            .expect("the read returned while the writer was busy")
            .expect("the read succeeded");
        assert_eq!(counts.favorites, 1);
    }

    #[test]
    fn a_write_commits_while_a_read_transaction_is_open() {
        let scratch = Scratch::new("write-behind-read");
        let layout = scratch.layout();
        let library = open(&layout, day(0)).expect("open");
        add_favorite(&library, "local:aaaa");

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (wrote_tx, wrote_rx) = mpsc::channel();
        let (read, wrote) = std::thread::scope(|scope| {
            let read = scope.spawn(|| {
                library
                    .reader
                    .call(move |connection| -> rusqlite::Result<(i64, i64)> {
                        connection.execute_batch("BEGIN")?;
                        let before: i64 =
                            connection.query_row("SELECT COUNT(*) FROM favorites", [], |row| {
                                row.get(0)
                            })?;
                        entered_tx.send(()).expect("the test is listening");
                        release_rx.recv().expect("the test releases the reader");
                        let after: i64 =
                            connection.query_row("SELECT COUNT(*) FROM favorites", [], |row| {
                                row.get(0)
                            })?;
                        connection.execute_batch("COMMIT")?;
                        Ok((before, after))
                    })
            });
            entered_rx
                .recv_timeout(WAIT)
                .expect("the read transaction is open");
            scope.spawn(|| {
                wrote_tx
                    .send(library.writer.submit(|connection| {
                        connection.execute(
                            "INSERT INTO favorites (kind, ref, added_at, anchors) \
                             VALUES ('track', 'local:bbbb', 0, NULL)",
                            [],
                        )
                    }))
                    .expect("the test listens");
            });
            let wrote = wrote_rx.recv_timeout(WAIT);
            release_tx.send(()).expect("the reader is waiting");
            (read.join().expect("the read thread"), wrote)
        });
        let wrote = wrote
            .expect("the write committed while the read was open")
            .expect("the write succeeded");
        assert_eq!(wrote, 1);
        let (before, after) = read.expect("the read succeeded");
        assert_eq!((before, after), (1, 1), "the open read keeps its snapshot");
        assert_eq!(library.counts().expect("counts").favorites, 2);
    }

    #[test]
    fn dropping_a_library_leaves_no_wal_or_shm_and_frees_the_file() {
        let scratch = Scratch::new("drop-wal");
        let layout = scratch.layout();
        let library = open(&layout, day(0)).expect("open");
        add_favorite(&library, "local:aaaa");
        assert!(sidecar(&layout.database, "-wal").exists());
        drop(library);

        assert!(
            !sidecar(&layout.database, "-wal").exists(),
            "the last connection checkpointed the WAL"
        );
        assert!(!sidecar(&layout.database, "-shm").exists());
        std::fs::remove_file(&layout.database).expect("no connection still holds the file");
        assert_eq!(bytes_of(&layout.database), None);
    }
}
