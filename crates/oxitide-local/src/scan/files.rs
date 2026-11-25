//! The scanner's only way to touch a library folder.
//!
//! Everything the scan reads, lists, hashes or deletes goes through
//! [`ScanFiles`]. Production uses [`SystemFiles`]; a test can wrap it and
//! count calls, which is how "a no-change rescan opens no audio file" is
//! proven without asserting on time. The scanner performs no other file
//! operation, so the seam is complete.
//!
//! Library folders are read-only to OxiTide (V2-D10). The one write here is
//! [`ScanFiles::remove_file`], used only for a leftover
//! `.<name>.oxitide-tmp` file that a crashed tag write left behind (V2-D33).

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::audio_key::{audio_key, AudioKey, AudioKeyError};
use crate::index::mtime_nanos;
use crate::tags::{self, Cover, FileTags, TagError};

/// What one directory entry is, as far as the walk is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    /// A symbolic link, a junction or another reparse point. Never followed
    /// and never indexed.
    Link,
    Other,
}

/// A file's identity for the unchanged check: size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch; see
    /// [`mtime_nanos`].
    pub mtime: i64,
    /// Creation time in nanoseconds since the Unix epoch, where the filesystem has one.
    /// It is **not** part of the unchanged check (only the added time reads it, M6 T44).
    pub created: Option<i64>,
}

impl FileStamp {
    /// When the file counts as added, in Unix seconds: its creation time, else its
    /// modification time (V2-D15). A time before 1970 reads as the modification time.
    pub fn added_seconds(&self) -> i64 {
        const NANOS: i64 = 1_000_000_000;
        self.created
            .filter(|created| *created > 0)
            .unwrap_or(self.mtime)
            .div_euclid(NANOS)
    }
}

/// One directory entry as [`ScanFiles::read_dir`] reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanEntry {
    pub name: OsString,
    pub kind: EntryKind,
    /// Hidden or system, and therefore not part of the library (V2-D8). The
    /// flag is per platform: the hidden and system attributes on Windows, a
    /// leading dot on Unix. A leftover `.<name>.oxitide-tmp` is deleted even
    /// when it is hidden (V2-D33).
    pub skip: bool,
    /// `None` when the entry could not be inspected, or for anything that is
    /// not a file. The scanner reports a missing stamp and leaves an indexed
    /// location alone rather than treating the file as gone.
    pub stamp: Option<FileStamp>,
}

/// The file operations a scan performs.
pub trait ScanFiles {
    /// Lists one directory. An error means the listing is unusable and the
    /// root's walk is incomplete, so nothing is removed from it.
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<ScanEntry>>;

    /// Reads the indexed tags and the embedded cover of one audio file.
    fn read_tags_and_cover(&self, path: &Path) -> Result<(FileTags, Option<Cover>), TagError>;

    /// Derives one file's audio key.
    fn audio_key(&self, path: &Path) -> Result<AudioKey, AudioKeyError>;

    /// The album folder image (`cover` / `folder` / `front` `.jpg` / `.jpeg` /
    /// `.png`) of `dir`, if there is one.
    fn folder_cover(&self, dir: &Path) -> Option<PathBuf>;

    /// Reads an image file the scanner hashes for an art ref.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Deletes a leftover `.<name>.oxitide-tmp` file. The only write a scan
    /// ever performs in a library folder (V2-D33).
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Whether `path` exists (a link counts, and is not followed). `Err` when
    /// that cannot be told; the scan then keeps the leftover beside it. The
    /// default asks the filesystem.
    fn exists(&self, path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

/// The real filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFiles;

impl ScanFiles for SystemFiles {
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<ScanEntry>> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir)? {
            // A failed iteration makes the listing partial: returning the
            // partial list would let the scan remove files it never saw.
            let entry = entry?;
            let name = entry.file_name();
            let kind = match entry.file_type() {
                Ok(file_type) if file_type.is_symlink() => EntryKind::Link,
                Ok(file_type) if file_type.is_dir() => EntryKind::Directory,
                Ok(file_type) if file_type.is_file() => EntryKind::File,
                Ok(_) => EntryKind::Other,
                Err(_) => EntryKind::Other,
            };
            let metadata = entry.metadata().ok();
            let stamp = match (kind, &metadata) {
                (EntryKind::File, Some(metadata)) => {
                    metadata.modified().ok().map(|modified| FileStamp {
                        size: metadata.len(),
                        mtime: mtime_nanos(modified),
                        created: metadata.created().ok().map(mtime_nanos),
                    })
                }
                _ => None,
            };
            let skip = metadata
                .as_ref()
                .is_some_and(|metadata| is_hidden_or_system(&name, metadata));
            entries.push(ScanEntry {
                name,
                kind,
                skip,
                stamp,
            });
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    fn read_tags_and_cover(&self, path: &Path) -> Result<(FileTags, Option<Cover>), TagError> {
        tags::read_tags_and_cover(path)
    }

    fn audio_key(&self, path: &Path) -> Result<AudioKey, AudioKeyError> {
        audio_key(path)
    }

    fn folder_cover(&self, dir: &Path) -> Option<PathBuf> {
        tags::folder_cover(dir)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}

/// The hidden and system policy of the platform (V2-D8).
#[cfg(windows)]
fn is_hidden_or_system(_name: &OsString, metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

/// Unix has no system attribute; a leading dot is the convention.
#[cfg(not(windows))]
fn is_hidden_or_system(name: &OsString, _metadata: &fs::Metadata) -> bool {
    match name.to_str() {
        Some(name) => name.starts_with('.'),
        // A name that is not valid Unicode cannot be indexed either; treat it
        // like any other entry that is not part of the library.
        None => name.to_string_lossy().starts_with('.'),
    }
}
