//! The atomic tag write path of a local audio file (V2-D10, V2-D33, V2-D39).
//!
//! This is the only code in OxiTide that changes a file in a library folder,
//! and it is written so that **the original is never damaged**: the tags are
//! written into a copy, the copy is proven to be the same audio with the
//! requested fields, and only then does it take the original's place. Any
//! failure before that point deletes the copy and leaves the original exactly
//! as it was, byte for byte.
//!
//! # The procedure ([`write_tags`])
//!
//! 1. **Checks:** the request is valid, the file is a type the editor writes
//!    (FLAC, MP3, M4A, Ogg Vorbis), its audio key is not the `meta:` fallback
//!    (that key changes with the tags it hashes), the file is not read-only,
//!    its folder is writable, and the volume has room for a second copy.
//! 2. **Copy** the original to `.<name>.oxitide-tmp` in the same folder (the
//!    same volume, which an atomic replace needs).
//! 3. **Write** the tags into the copy (see [`apply`]'s formats) and flush it.
//! 4. **Verify** the copy: every field reads back as requested and every other
//!    field is unchanged; for an MP3 the ID3v2 frames are exactly the planned
//!    ones; the audio key equals the expected one, and (a FLAC key reads the
//!    header only) the packet hash equals the original's; the first frames
//!    decode.
//! 5. **Replace** the original (see `replace`); a file another program holds
//!    without delete sharing is retried and then reported as
//!    [`WriteError::InUse`].
//! 6. **Index:** the caller records the new size, modification time and tags
//!    ([`write_tags_and_index`], or `Index::update_written_location`).
//!
//! A crash between steps 2 and 5 leaves a `.<name>.oxitide-tmp` file. The next
//! scan of the folder deletes it **only when `<name>` still exists beside it**
//! (the original is then intact and the copy is only a copy). When the original
//! is missing, the copy may be the only copy of the file: the scan keeps it,
//! does not index or rename it, and reports it as
//! `scan::FailureKind::LeftoverKept` (not counted in `ScanReport::failed`),
//! so someone can rename it back.
//!
//! # Formats
//!
//! - **FLAC, Ogg Vorbis:** Vorbis comments; multi-values are repeated keys.
//! - **M4A:** `ilst` atoms; multi-values are several data entries of one atom.
//! - **MP3:** an existing ID3v2 tag keeps its version (2.3 or 2.4); a file with
//!   none gets 2.3 with UTF-16 text; v2.3 multi-values are joined with `"; "`
//!   (V2-D29 splits on it). An existing ID3v1 tag is updated, never added.
//!   ID3v2.2 and unsynchronised tags are refused. See [`id3v2`] for why this is
//!   not `lofty`'s writer.
//! - WAV, AIFF, Opus and everything else are refused with
//!   [`WriteError::UnsupportedFormat`]: they carry their tags in ways this path
//!   does not verify.
//!
//! # What the verification cannot see
//!
//! A cleared field reads back as set if another tag in the file also holds it
//! (an APE tag beside the ID3v2 tag): the app reads the first tag that has a
//! field, so the write is rejected with [`VerifyCheck::Field`] rather than
//! reported as done. The request cannot be applied to such a file.

mod apply;
mod change;
mod id3v2;
mod replace;
mod verify;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use lofty::file::FileType;
use oxitide_core::ArtRef;

use crate::audio_key::{self, AudioKey};
use crate::index::{album_id_of, folder_key, Index, LocationArt, LocationKey, WrittenLocation};
use crate::scan::{choose_located_art, FolderAlbums, FolderArts, SystemFiles, TEMP_SUFFIX};
use crate::tags::{self, Cover, FileTags};

pub use change::{CoverImage, CoverMime, Edit, InvalidReason, TagChange, TagField};

/// How a write retries and how much room it demands.
#[derive(Debug, Clone)]
pub struct WritePolicy {
    /// How many times the replace is tried while another program holds the
    /// file (at least one).
    pub in_use_attempts: u32,
    /// The wait before the second try; it doubles up to two seconds.
    pub in_use_delay: Duration,
    /// Free space demanded beyond the file's own size and a new cover.
    pub free_space_margin: u64,
}

impl Default for WritePolicy {
    fn default() -> Self {
        Self {
            in_use_attempts: 5,
            in_use_delay: Duration::from_millis(150),
            free_space_margin: 8 * 1024 * 1024,
        }
    }
}

/// The step of the procedure an I/O error happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStep {
    /// Reading the original.
    Inspect,
    /// Creating or filling the copy.
    Copy,
    /// Writing the tags into the copy.
    Edit,
    /// Verifying the copy.
    Verify,
    /// Replacing the original.
    Replace,
}

impl std::fmt::Display for WriteStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            WriteStep::Inspect => "reading the file",
            WriteStep::Copy => "copying the file",
            WriteStep::Edit => "writing the tags",
            WriteStep::Verify => "verifying the copy",
            WriteStep::Replace => "replacing the file",
        })
    }
}

/// What a verification found wrong with the copy.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VerifyCheck {
    /// A field read back differently from what was requested.
    #[error("the {0} did not read back as requested")]
    Field(TagField),
    /// A field the request did not touch read back differently.
    #[error("the {0} of the file changed")]
    Untouched(&'static str),
    /// The ID3v2 frames in the copy are not the planned ones.
    #[error("the ID3v2 frames are not the planned ones")]
    Frames,
    /// The copy's audio key is not the original's.
    #[error("the audio key changed")]
    AudioKey,
    /// The copy's audio packets are not the original's.
    #[error("the audio packets changed")]
    AudioPackets,
    /// The copy's first frames do not decode.
    #[error("the first frames do not decode")]
    Decode,
}

/// A tag the editor cannot rewrite without changing it in ways it must not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TagProblem {
    /// Converting an ID3v2.2 tag would break "files are never converted".
    #[error("the file has an ID3v2.2 tag")]
    Id3v22,
    #[error("the file has an ID3v2 tag of an unknown version")]
    Id3v2UnknownVersion,
    /// A tag-level unsynchronisation flag changes what frame sizes mean.
    #[error("the ID3v2 tag is unsynchronised")]
    Id3v2Unsynchronised,
    /// A frame size, the header or the bytes after the frames are not what a
    /// tag has.
    #[error("the ID3v2 tag is damaged")]
    Id3v2Damaged,
    #[error("the ID3v2 tag would be too large")]
    Id3v2TooLarge,
    /// `lofty` would write that tag again as ID3v2.4.
    #[error("the FLAC file has an ID3v2 tag")]
    FlacId3v2,
}

/// Why a write did not happen, or did not finish. Except for
/// [`WriteError::OriginalMissing`] (a replace that removed the original and
/// then could not put the copy in its place, which `ReplaceFileW` can do and a
/// non-atomic replace on FAT can too), the original file is exactly as it was.
///
/// No variant carries a tag value, so a message may be logged.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The file's key is the `meta:` fallback: its id would change with the
    /// tags (V2-D32), so it cannot be edited.
    #[error("the file cannot be identified reliably, so its tags cannot be edited")]
    NotReliable,
    /// The request touches no field.
    #[error("the change touches no field")]
    NothingToWrite,
    /// The request is invalid; nothing was opened.
    #[error("invalid {field}: {reason}")]
    InvalidChange {
        field: TagField,
        reason: InvalidReason,
    },
    /// A file type the editor does not write.
    #[error("this kind of file cannot be edited")]
    UnsupportedFormat,
    /// A tag the editor cannot rewrite without changing it in ways it must not.
    #[error("the tag cannot be edited safely: {0}")]
    UnsupportedTag(TagProblem),
    /// The original could not be read as audio.
    #[error("the file cannot be read as audio: {0}")]
    Unreadable(String),
    /// The file has the read-only attribute.
    #[error("the file is read-only")]
    ReadOnly,
    /// The folder does not allow creating the copy.
    #[error("the folder is not writable")]
    FolderNotWritable,
    /// The volume has no room for the copy.
    #[error("not enough free space: {needed} bytes needed, {available} available")]
    NoSpace { needed: u64, available: u64 },
    /// Another write of the same file is running.
    #[error("another write of this file is in progress")]
    Busy,
    /// Another program holds the file and does not allow it to be replaced.
    #[error("the file is in use by another program")]
    InUse,
    /// The file's audio is not the audio the index knows: it changed after the
    /// last scan.
    #[error("the file changed since it was scanned")]
    Stale,
    /// An I/O failure.
    #[error("{step} failed: {source}")]
    Io {
        step: WriteStep,
        #[source]
        source: io::Error,
    },
    /// `lofty` could not write the tag.
    #[error("the tag could not be written: {0}")]
    Format(String),
    /// The copy failed verification and was discarded.
    #[error("the written copy failed verification: {0}")]
    VerifyFailed(VerifyCheck),
    /// The operating system refused the replace.
    #[error("the file could not be replaced: {message}")]
    Replace { code: Option<i32>, message: String },
    /// The replace failed in a way that left no file under the original name,
    /// and the verified copy could not be renamed into place either. The copy
    /// is **kept** at `copy`: it is the only copy of the file. A scan keeps it
    /// too, because the original beside it is missing, and reports it as
    /// `scan::FailureKind::LeftoverKept`; the caller can rename it into place.
    /// Nothing deletes it.
    #[error("the file is missing after a failed replace; its verified copy was kept")]
    OriginalMissing { copy: PathBuf },
}

impl WriteError {
    fn io(step: WriteStep, source: io::Error) -> Self {
        WriteError::Io { step, source }
    }

    fn inspect(source: io::Error) -> Self {
        Self::io(WriteStep::Inspect, source)
    }

    fn copy(source: io::Error) -> Self {
        Self::io(WriteStep::Copy, source)
    }

    /// An I/O error while editing the copy.
    pub(crate) fn edit(source: io::Error) -> Self {
        Self::io(WriteStep::Edit, source)
    }

    fn verify_io(source: io::Error) -> Self {
        Self::io(WriteStep::Verify, source)
    }
}

/// The tag format the file now carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrittenFormat {
    Flac,
    OggVorbis,
    M4a,
    /// An MP3 with an ID3v2 tag of this minor version (3 or 4).
    Mp3 {
        id3v2_version: u8,
    },
}

/// How the original was replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceMethod {
    /// Windows `ReplaceFileW`: the original's creation time, attributes,
    /// security descriptor and streams are kept.
    ReplaceFile,
    /// Windows `MoveFileExW` after copying attributes and creation time (the
    /// volume rejected `ReplaceFileW`).
    MoveFile,
    /// `rename` over the original.
    Rename,
}

/// The cover the file holds after the write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverSummary {
    pub art: ArtRef,
    pub size: u64,
}

/// What one successful write did.
#[derive(Debug, Clone)]
pub struct WriteReport {
    /// The fields the request touched.
    pub fields: Vec<TagField>,
    pub format: WrittenFormat,
    pub replaced: ReplaceMethod,
    /// The file's size after the write.
    pub size: u64,
    /// The file's modification time after the write, in the index's form
    /// ([`crate::index::mtime_nanos`]).
    pub mtime: i64,
    /// The tags the file now has, read the way a scan reads them.
    pub tags: FileTags,
    /// The embedded cover the file now has (V2-D30), if any.
    pub cover: Option<CoverSummary>,
}

/// Writes the fields of `change` into the file at `path`, atomically (see the
/// module documentation), with the default [`WritePolicy`].
///
/// `expected_key` is the file's audio key from the index (its track id): the
/// write is rejected if the audio of the rewritten copy does not match it. A
/// `meta:` key is refused up front.
///
/// Blocking: reads and writes the whole file, and may wait for another
/// program to let go of it. Call it from a blocking context.
pub fn write_tags(
    path: &Path,
    change: &TagChange,
    expected_key: &AudioKey,
) -> Result<WriteReport, WriteError> {
    write_tags_with(path, change, expected_key, &WritePolicy::default())
}

/// [`write_tags`] with an explicit policy.
pub fn write_tags_with(
    path: &Path,
    change: &TagChange,
    expected_key: &AudioKey,
    policy: &WritePolicy,
) -> Result<WriteReport, WriteError> {
    write_inner(path, change, expected_key, policy, &Hooks::default())
}

/// A file written and, when the index could be updated, its row updated.
#[derive(Debug)]
pub struct IndexedWrite {
    pub report: WriteReport,
    /// Why the index row was not updated, if it was not. The file is written
    /// either way; the next scan notices its new size and modification time
    /// and re-reads it.
    pub index_error: Option<String>,
}

/// [`write_tags`] for a file the index knows, then V2-D33 step 6: the
/// location's row gets the new size, modification time, tags and art without
/// a rescan, on the index's writer thread, keeping its audio key.
///
/// `prefer_folder_art` is the setting of V2-D30.
pub fn write_tags_and_index(
    index: &Index,
    location: &LocationKey,
    path: &Path,
    change: &TagChange,
    expected_key: &AudioKey,
    prefer_folder_art: bool,
) -> Result<IndexedWrite, WriteError> {
    let report = write_tags(path, change, expected_key)?;
    let index_error = record_in_index(index, location, path, &report, prefer_folder_art)
        .err()
        .map(|error| error.to_string());
    Ok(IndexedWrite {
        report,
        index_error,
    })
}

/// Records a finished write in the index (see [`write_tags_and_index`]).
pub fn record_in_index(
    index: &Index,
    location: &LocationKey,
    path: &Path,
    report: &WriteReport,
    prefer_folder_art: bool,
) -> Result<(), crate::index::Error> {
    let embedded = report.cover.as_ref().map(|cover| LocationArt {
        art: cover.art.clone(),
        origin: crate::index::ArtOrigin::Embedded,
        size: cover.size,
    });
    let art = located_art(
        index,
        location,
        path,
        &report.tags,
        embedded,
        prefer_folder_art,
    )?;
    index.update_written_location(
        location,
        WrittenLocation {
            size: report.size,
            mtime: report.mtime,
            tags: report.tags.clone(),
            art,
        },
    )
}

/// The art a location is indexed with: the embedded cover or the folder image,
/// by the V2-D30 preference. The folder image counts only when the folder holds
/// one album, this file's album as `tags` now name it included.
fn located_art(
    index: &Index,
    location: &LocationKey,
    path: &Path,
    tags: &FileTags,
    embedded: Option<LocationArt>,
    prefer_folder_art: bool,
) -> Result<Option<LocationArt>, crate::index::Error> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let folder = if prefer_folder_art || embedded.is_none() {
        let relative = location.relative_path.as_str();
        let mut albums: FolderAlbums = index
            .folder_albums(&location.root, folder_key(relative), relative)?
            .into_iter()
            .collect();
        albums.add(album_id_of(relative, tags));
        if albums.one_album() {
            FolderArts::default().get(dir, &SystemFiles).cloned()
        } else {
            None
        }
    } else {
        None
    };
    Ok(choose_located_art(
        embedded,
        folder.as_ref(),
        prefer_folder_art,
    ))
}

/// Records the file now at `path` in the index as it is, for a location whose
/// file was put back by hand (the tag editor's *Restore* of a kept copy): its
/// size, modification time, tags and art are read from the file, and its track
/// stays. The error text carries no tag value.
pub fn record_file_in_index(
    index: &Index,
    location: &LocationKey,
    path: &Path,
    prefer_folder_art: bool,
) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    let (tags, cover) = tags::read_tags_and_cover(path).map_err(|error| error.to_string())?;
    let embedded = cover.as_ref().map(|cover| LocationArt {
        art: tags::art_ref(&cover.data),
        origin: crate::index::ArtOrigin::Embedded,
        size: u64::try_from(cover.data.len()).unwrap_or(u64::MAX),
    });
    let art = located_art(index, location, path, &tags, embedded, prefer_folder_art)
        .map_err(|error| error.to_string())?;
    index
        .update_written_location(
            location,
            WrittenLocation {
                size: metadata.len(),
                mtime: metadata.modified().map_or(0, crate::index::mtime_nanos),
                tags,
                art,
            },
        )
        .map_err(|error| error.to_string())
}

/// The tag format name of a file the editor writes (`flac`, `mp3`, `m4a` or
/// `ogg`), from its name; `None` for a type it refuses
/// ([`WriteError::UnsupportedFormat`]).
pub fn writable_format(path: &Path) -> Option<&'static str> {
    match apply::writable_type(FileType::from_path(path))? {
        FileType::Flac => Some("flac"),
        FileType::Mpeg => Some("mp3"),
        FileType::Mp4 => Some("m4a"),
        FileType::Vorbis => Some("ogg"),
        _ => None,
    }
}

/// Where a write of the file at `path` keeps its copy (`.<name>.oxitide-tmp`
/// beside it): the file [`WriteError::OriginalMissing`] reports.
pub fn copy_path(path: &Path) -> Option<PathBuf> {
    temp_path(path).ok()
}

/// Test seams: closures run between the steps, so a test can fail a step the
/// real world fails rarely.
#[derive(Default)]
struct Hooks<'a> {
    after_copy: Option<Hook<'a>>,
    after_edit: Option<Hook<'a>>,
    before_replace: Option<Hook<'a>>,
}

/// A closure run on the copy between two steps.
type Hook<'a> = &'a dyn Fn(&Path) -> io::Result<()>;

/// What the original's name holds after a replace failed.
#[derive(Debug, PartialEq, Eq)]
enum Aftermath {
    /// The original is still there: the copy is only a copy and may go.
    OriginalIntact,
    /// The original was gone (`ReplaceFileW` removes it before it moves the
    /// copy in, and a replacing move on FAT is not atomic) and the copy has
    /// been renamed into its place.
    Restored,
    /// The original is gone, or cannot be looked at, and the copy could not be
    /// renamed: the copy may be the only one, so it must not be deleted.
    CopyKept,
}

/// Decides what a failed replace left behind, and never deletes the one copy
/// of a file: when the original is missing the verified copy takes its name.
fn settle_failed_replace(original: &Path, copy: &Path) -> Aftermath {
    match fs::symlink_metadata(original) {
        Ok(_) => Aftermath::OriginalIntact,
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::rename(copy, original) {
            Ok(()) => Aftermath::Restored,
            Err(_) => Aftermath::CopyKept,
        },
        // Not knowing is not a reason to delete.
        Err(_) => Aftermath::CopyKept,
    }
}

/// Paths of files being written by this process.
static IN_FLIGHT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn in_flight_key(path: &Path) -> String {
    // Windows file names are case-insensitive.
    if cfg!(windows) {
        path.to_string_lossy().to_lowercase()
    } else {
        path.to_string_lossy().into_owned()
    }
}

/// Whether this process is writing the file at `original` right now. The
/// scan asks before it deletes a `.<name>.oxitide-tmp` file: that one is not a
/// leftover.
pub(crate) fn is_writing(original: &Path) -> bool {
    IN_FLIGHT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(&in_flight_key(original))
}

struct InFlight(String);

impl InFlight {
    fn acquire(path: &Path) -> Result<Self, WriteError> {
        let key = in_flight_key(path);
        let mut set = IN_FLIGHT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !set.insert(key.clone()) {
            return Err(WriteError::Busy);
        }
        Ok(Self(key))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.0);
    }
}

/// Deletes the copy unless the write succeeded.
struct TempGuard {
    path: PathBuf,
    armed: bool,
}

impl TempGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// `.<name>.oxitide-tmp` beside `path`.
fn temp_path(path: &Path) -> Result<PathBuf, WriteError> {
    let name = path.file_name().ok_or_else(|| {
        WriteError::inspect(io::Error::new(io::ErrorKind::InvalidInput, "no file name"))
    })?;
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(TEMP_SUFFIX);
    Ok(path.with_file_name(temp))
}

fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn write_inner(
    path: &Path,
    change: &TagChange,
    expected_key: &AudioKey,
    policy: &WritePolicy,
    hooks: &Hooks<'_>,
) -> Result<WriteReport, WriteError> {
    // 1. Checks that touch no file.
    if matches!(expected_key, AudioKey::Meta(_)) {
        return Err(WriteError::NotReliable);
    }
    let plan = change::validate(change)?;
    let file_type =
        apply::writable_type(FileType::from_path(path)).ok_or(WriteError::UnsupportedFormat)?;
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_owned);
    let temp = temp_path(path)?;

    let metadata = fs::metadata(path).map_err(WriteError::inspect)?;
    if !metadata.is_file() {
        return Err(WriteError::inspect(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a file",
        )));
    }
    if metadata.permissions().readonly() {
        return Err(WriteError::ReadOnly);
    }
    let cover_bytes = match &plan.cover {
        Some(Edit::Set(cover)) => cover.data.len() as u64,
        _ => 0,
    };
    let needed = metadata
        .len()
        .saturating_add(cover_bytes)
        .saturating_add(policy.free_space_margin);
    if let Some(available) = replace::free_space(folder_of(path)) {
        if available < needed {
            return Err(WriteError::NoSpace { needed, available });
        }
    }

    // Reading the original comes before the copy: a file whose tags or header cannot
    // be read is refused without writing anything.
    let before = verify::read(path, file_type)?;

    let _in_flight = InFlight::acquire(path)?;
    let extension = extension.as_deref();

    // A FLAC key reads the header only, so its frames are compared too. Hashing them is most of
    // a write's time and reads one file each: the original's go while the copy is made, the
    // copy's while the rest of it is verified.
    let hash_frames = matches!(expected_key, AudioKey::FlacMd5(_));
    // Out here, so a failed write deletes the copy when no thread reads it any more.
    let mut guard = TempGuard {
        path: temp.clone(),
        armed: false,
    };
    let (edited, after) = thread::scope(|scope| {
        let original_packets =
            hash_frames.then(|| scope.spawn(move || audio_key::packet_hash(path, extension)));

        // 2. Copy. A stale copy from a crashed write is ours to remove; anything
        // else at that name (a folder, a file that cannot be removed) stops the
        // write before it starts.
        match fs::symlink_metadata(&temp) {
            Ok(_) => fs::remove_file(&temp).map_err(WriteError::copy)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(WriteError::copy(error)),
        }
        copy_to_temp(path, &temp)?;
        guard.armed = true;
        if let Some(hook) = hooks.after_copy {
            hook(&temp).map_err(WriteError::copy)?;
        }

        // 3. Write the tags into the copy.
        let edited = {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&temp)
                .map_err(WriteError::edit)?;
            let edited = apply::edit_copy(&mut file, file_type, &plan)?;
            file.sync_all().map_err(WriteError::edit)?;
            edited
        };
        if let Some(hook) = hooks.after_edit {
            hook(&temp).map_err(WriteError::edit)?;
        }

        // 4. Verify.
        let copy = temp.as_path();
        let copy_packets =
            hash_frames.then(|| scope.spawn(move || audio_key::packet_hash(copy, extension)));
        // The original first: when its own audio cannot be read, that is what is wrong.
        let original_packets = original_packets
            .map(joined)
            .transpose()
            .map_err(|error| WriteError::Unreadable(error.to_string()))?;
        let after = verify::read(&temp, file_type)?;
        let expected = before.fields.expected(&plan)?;
        if let Some(check) = after.fields.first_difference(&expected) {
            return Err(WriteError::VerifyFailed(check));
        }
        if let Some(head) = &edited.id3v2 {
            let mut file = File::open(&temp).map_err(WriteError::verify_io)?;
            let written = id3v2::read_head(&mut file)?;
            if written.as_ref().map(|w| (w.version, &w.frames))
                != Some((head.version, &head.frames))
            {
                return Err(WriteError::VerifyFailed(VerifyCheck::Frames));
            }
        }
        verify::decodes(&temp, extension)
            .map_err(|_| WriteError::VerifyFailed(VerifyCheck::Decode))?;
        verify_audio(
            path,
            &temp,
            extension,
            expected_key,
            original_packets.zip(copy_packets.map(joined)),
        )?;
        Ok((edited, after))
    })?;

    // 5. Replace.
    if let Some(hook) = hooks.before_replace {
        hook(&temp).map_err(|error| WriteError::io(WriteStep::Replace, error))?;
    }
    let replaced = match replace::replace(path, &temp, policy) {
        Ok(method) => method,
        Err(failure) => match settle_failed_replace(path, &temp) {
            Aftermath::OriginalIntact => {
                return Err(match failure {
                    replace::ReplaceFailure::InUse => WriteError::InUse,
                    replace::ReplaceFailure::Other { code, message } => {
                        WriteError::Replace { code, message }
                    }
                })
            }
            // The verified copy was put in the original's place after all.
            Aftermath::Restored => ReplaceMethod::Rename,
            Aftermath::CopyKept => {
                guard.disarm();
                return Err(WriteError::OriginalMissing { copy: temp });
            }
        },
    };
    guard.disarm();

    // The file is replaced; what is left is the report.
    let (size, mtime) = match fs::metadata(path) {
        Ok(metadata) => (
            metadata.len(),
            metadata.modified().map_or(0, crate::index::mtime_nanos),
        ),
        Err(_) => (0, 0),
    };
    Ok(WriteReport {
        fields: change.fields(),
        format: edited.format,
        replaced,
        size,
        mtime,
        cover: after.cover.as_ref().map(cover_summary),
        tags: after.tags,
    })
}

fn cover_summary(cover: &Cover) -> CoverSummary {
    CoverSummary {
        art: tags::art_ref(&cover.data),
        size: u64::try_from(cover.data.len()).unwrap_or(u64::MAX),
    }
}

/// Copies the original into a new file at `temp` and flushes it.
fn copy_to_temp(original: &Path, temp: &Path) -> Result<(), WriteError> {
    let mut source = File::open(original).map_err(WriteError::inspect)?;
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::PermissionDenied {
                WriteError::FolderNotWritable
            } else {
                WriteError::copy(error)
            }
        })?;
    // From here the copy exists: a failure must not leave it behind.
    let result = io::copy(&mut source, &mut target)
        .and_then(|_| target.sync_all())
        .map_err(WriteError::copy);
    if result.is_err() {
        drop(target);
        let _ = fs::remove_file(temp);
    }
    result
}

/// What a hashing thread found; a panic in it is this thread's too.
fn joined<T>(thread: thread::ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The audio of the copy is the audio of the original. `packets`: the original's packet hash,
/// and the copy's, for a file whose key does not cover them.
fn verify_audio(
    original: &Path,
    copy: &Path,
    extension: Option<&str>,
    expected_key: &AudioKey,
    packets: Option<(u128, Result<u128, audio_key::AudioKeyError>)>,
) -> Result<(), WriteError> {
    let file = File::open(copy).map_err(WriteError::verify_io)?;
    let key = match audio_key::audio_key_from_source(file, extension) {
        Ok(key) => key,
        Err(audio_key::AudioKeyError::Io(error)) => return Err(WriteError::verify_io(error)),
        // A copy whose audio cannot be read to the end is not the audio of an
        // original that could.
        Err(_) => return Err(WriteError::VerifyFailed(VerifyCheck::AudioKey)),
    };
    if &key != expected_key {
        // Either the write changed the audio, or the file was not the audio the
        // index knows to begin with.
        return Err(match audio_key::audio_key(original) {
            Ok(current) if &current != expected_key => WriteError::Stale,
            _ => WriteError::VerifyFailed(VerifyCheck::AudioKey),
        });
    }
    if let Some((expected, copied)) = packets {
        let packets = match copied {
            Ok(packets) => packets,
            Err(audio_key::AudioKeyError::Io(error)) => return Err(WriteError::verify_io(error)),
            Err(_) => return Err(WriteError::VerifyFailed(VerifyCheck::AudioPackets)),
        };
        if packets != expected {
            return Err(WriteError::VerifyFailed(VerifyCheck::AudioPackets));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
