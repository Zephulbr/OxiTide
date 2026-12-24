//! `local.db`, the Local index (V2-D6, V2-D7, V2-D8, V2-D23, V2-D29).
//!
//! Every id in this database is derived from file content (the audio key) or
//! from a normalised grouping key (album and artist refs), never from a row:
//! the file is a rebuildable cache, and deleting it and scanning again
//! reproduces the same track, album and artist refs (V2-D31).
//!
//! # Locations
//!
//! Library roots live in `config.toml` (V2-D7), not here. A location stores
//! its root as the volume identity plus the path inside the volume, so a USB
//! drive that returns as `F:` instead of `E:` still holds the same library and
//! a rebuilt index matches the same files. Tags belong to locations (V2-D6):
//! the same audio on an album and on a compilation is one track with two
//! locations, each with its own title, album and numbers.
//!
//! A location is listed as soon as its tags are read and stays *indexing* (no
//! track, therefore no ref) until its audio key is attached (V2-D8).
//!
//! # Threads
//!
//! Writes go through one writer thread ([`db::Writer`]); reads use two
//! read-only connections behind mutexes, one for the library reads and one for
//! the engine's track lookup. All methods are blocking: call them from a
//! blocking context, not from an async runtime thread (V2-D23).

mod closest;
mod fetched;
mod genres;
mod read;
mod schema;
mod write;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OpenFlags};

use crate::db::{self, Synchronous};

pub use fetched::{ArtService, FetchedArt, FetchedKind, WantedAlbum, WantedArtist};
pub use read::{
    ArtistRole, Counts, ExistingFile, FolderItem, FolderStats, IndexedPath, LocalLocation,
    LocalTrack, ScanRules,
};
pub(crate) use write::{album_id_of, folder_key};
pub use write::{
    mtime_nanos, ArtOrigin, ForgetReport, KeyedLocation, LocationArt, LocationKey, NewLocation,
    WrittenLocation,
};

/// The index file's name in the app data root (V2-D23: never on a library
/// volume or a network share).
pub const DATABASE_FILE_NAME: &str = "local.db";

/// What opening `local.db` had to do, for the caller's notice (V2-D31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenStatus {
    /// The file was current; nothing was moved.
    Ready,
    /// A file written by a newer build was renamed aside and an empty index
    /// created; a rescan rebuilds it.
    RebuiltNewer {
        found: u32,
        supported: u32,
        renamed_to: PathBuf,
    },
    /// A damaged file was renamed aside (never deleted) and an empty index
    /// created; a rescan rebuilds it.
    RebuiltCorrupt { reason: String, renamed_to: PathBuf },
}

/// An open index and what opening it did.
#[derive(Debug)]
pub struct Opened {
    pub index: Index,
    pub status: OpenStatus,
}

/// The Local index. `Send + Sync`: the writer thread owns the write
/// connection and every reader serialises on one read-only connection.
pub struct Index {
    writer: db::Writer,
    reader: Mutex<Connection>,
    /// A second read connection for the track lookup the engine's resolver
    /// makes, so a library query holding `reader` cannot delay playback.
    playback: Mutex<Connection>,
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index").field("path", &self.path()).finish()
    }
}

/// Why the index could not be opened or used.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] db::Error),
    #[error("cannot move the unusable database {path:?} aside: {source}")]
    Rename {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the database is still unusable after it was moved aside")]
    StillUnusable,
    #[error("not a relative library path: {0}")]
    InvalidPath(String),
    #[error("no indexed location at {0}")]
    UnknownLocation(String),
    #[error(transparent)]
    Ref(#[from] oxitide_core::RefError),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(db::Error::Sqlite(error))
    }
}

impl Index {
    /// Opens (or creates) `local.db`.
    ///
    /// A file from a newer build or a damaged one is renamed aside and
    /// replaced by an empty index, and the returned [`OpenStatus`] says which
    /// happened (V2-D31). Blocking: opens and migrates on the writer thread,
    /// but the caller waits.
    pub fn open(path: impl Into<PathBuf>) -> Result<Opened, Error> {
        let path = path.into();
        let database = database(&path);
        match db::Writer::spawn(database.clone())? {
            db::OpenOutcome::Ready(writer) => finish(writer, &path, OpenStatus::Ready),
            db::OpenOutcome::Newer { found, supported } => {
                let renamed_to =
                    db::rename_newer(&path, found).map_err(|source| Error::Rename {
                        path: path.clone(),
                        source,
                    })?;
                let writer = spawn_empty(&database)?;
                finish(
                    writer,
                    &path,
                    OpenStatus::RebuiltNewer {
                        found,
                        supported,
                        renamed_to,
                    },
                )
            }
            db::OpenOutcome::Corrupt { reason } => {
                let renamed_to = db::rename_corrupt(&path).map_err(|source| Error::Rename {
                    path: path.clone(),
                    source,
                })?;
                let writer = spawn_empty(&database)?;
                finish(
                    writer,
                    &path,
                    OpenStatus::RebuiltCorrupt { reason, renamed_to },
                )
            }
        }
    }

    /// The path of the database file.
    pub fn path(&self) -> &Path {
        self.writer.path()
    }

    pub(crate) fn writer(&self) -> &db::Writer {
        &self.writer
    }

    pub(crate) fn reader(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock must not take every later read down
        // with it: the connection itself is still usable after a job panic.
        self.reader
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn playback(&self) -> MutexGuard<'_, Connection> {
        self.playback
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn database(path: &Path) -> db::Database {
    db::Database::new(path, schema::MIGRATIONS, Synchronous::Normal)
}

/// Opens the writer again after the unusable file was renamed away; the path
/// is empty, so the outcome can only be `Ready`.
fn spawn_empty(database: &db::Database) -> Result<db::Writer, Error> {
    match db::Writer::spawn(database.clone())? {
        db::OpenOutcome::Ready(writer) => Ok(writer),
        db::OpenOutcome::Newer { .. } | db::OpenOutcome::Corrupt { .. } => {
            Err(Error::StillUnusable)
        }
    }
}

fn finish(writer: db::Writer, path: &Path, status: OpenStatus) -> Result<Opened, Error> {
    // Open the read connections on the writer thread too: no `rusqlite` call
    // then happens on whatever thread called `Index::open`.
    let reader_path = path.to_path_buf();
    let reader = writer.submit(move |_| open_reader(&reader_path))?;
    let playback_path = path.to_path_buf();
    let playback = writer.submit(move |_| open_reader(&playback_path))?;
    Ok(Opened {
        index: Index {
            writer,
            reader: Mutex::new(reader),
            playback: Mutex::new(playback),
        },
        status,
    })
}

/// A fresh read-only connection to the index file. The tag-health pass opens its own
/// (`health`), so a pass over the whole library never holds the connection the library
/// views read through.
pub(crate) fn open_reader(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let reader = Connection::open_with_flags(path, flags)?;
    reader.busy_timeout(db::BUSY_TIMEOUT)?;
    Ok(reader)
}
