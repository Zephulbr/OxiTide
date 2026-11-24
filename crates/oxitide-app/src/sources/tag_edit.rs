//! The tag editor's logic (V2-D39, V2-D33, V2-D32, V2-D12): reading a file's full
//! tag set, the cover picker's tokens, the write job and *Restore*. The Tauri
//! commands in `commands.rs` are thin shells over the functions here, which take
//! their surroundings (the index, the catalog, `library.db`, the event sink) as
//! values, so the tests run them over temp folders.
//!
//! # Threads
//!
//! A write job runs on one plain `std::thread` (never a runtime worker or the
//! blocking pool: it holds a file open for a long time and may wait for another
//! program to let go of it) and answers through a oneshot channel; `library.db`
//! is reached through its `Library` write API from that thread. Tag reads run on
//! the blocking pool.
//!
//! # Scans
//!
//! A job claims the [`WriteGate`](super::scan_host::WriteGate) before it does
//! anything: it **waits** for a running scan to end (the UI shows "waiting for the
//! scan"), and a scan that is due meanwhile waits for the job. So a scan never
//! reads a file the job is about to replace and then commits the old tags over
//! the job's own index update.
//!
//! # Errors
//!
//! Every failure is a stable code with an English fallback message; **no message
//! contains a tag value**, and nothing here logs one.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use oxitide_core::{AlbumRef, ArtRef, TrackRef};
use oxitide_local::audio_key::{AudioKey, LOCAL_SOURCE_KEY};
use oxitide_local::index::{Index, LocationKey};
use oxitide_local::tag_write::{
    self, CoverImage, CoverMime, Edit, InvalidReason, TagChange, WriteError, WritePolicy,
};
use oxitide_local::tags;
use oxitide_local::volume::LibraryRoot;
use serde::{Deserialize, Serialize};

use super::local::LocalLibrary;
use super::scan_host::WriteClaim;
use crate::library::favorites;
use crate::library::Library as LibraryFile;

/// The most bytes an embedded cover may have (the writer's own limit).
pub const COVER_MAX_BYTES: u64 = 15 * 1024 * 1024;
/// How many picked covers are kept; a new pick evicts the oldest.
const COVER_SLOTS: usize = 2;
/// The side of the previews the editor shows.
const PREVIEW_SIDE: u32 = 192;
/// The longest job id.
const JOB_ID_MAX: usize = 64;
/// The most files one job may name.
pub const JOB_MAX_EDITS: usize = 20_000;

// ---------------------------------------------------------------------------
// Failures

/// Why one file, or one call, did not work: a stable `code`, the field and reason
/// when a value was refused, and an English fallback message. The UI words each
/// code itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub code: &'static str,
    pub field: Option<&'static str>,
    pub reason: Option<&'static str>,
    pub message: String,
}

impl Failure {
    pub fn new(code: &'static str, message: &str) -> Self {
        Self {
            code,
            field: None,
            reason: None,
            message: message.to_owned(),
        }
    }

    fn refused(field: &'static str, reason: &'static str, message: &str) -> Self {
        Self {
            code: "invalid",
            field: Some(field),
            reason: Some(reason),
            message: message.to_owned(),
        }
    }

    /// The `"<code>: <message>"` a command refuses with.
    pub fn into_error(self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

/// The stable identifier of an [`InvalidReason`].
fn reason_name(reason: InvalidReason) -> &'static str {
    match reason {
        InvalidReason::Empty => "empty",
        InvalidReason::TooLong => "too_long",
        InvalidReason::ControlCharacter => "control_character",
        InvalidReason::TooManyValues => "too_many_values",
        InvalidReason::Separator => "separator",
        InvalidReason::NumberRange => "number_range",
        InvalidReason::DateFormat => "date_format",
        InvalidReason::TotalWithoutNumber => "total_without_number",
        InvalidReason::NumberAboveTotal => "number_above_total",
        InvalidReason::CoverEmpty => "cover_empty",
        InvalidReason::CoverTooLarge => "cover_too_large",
        InvalidReason::CoverNotThatFormat => "cover_not_that_format",
        InvalidReason::CoverUnreadable => "cover_unreadable",
    }
}

/// The code and fixed message of a write error. A message is never built from
/// the error's own text: some carry operating system text, and none may carry a
/// tag value.
fn failure_of(error: &WriteError) -> Failure {
    use std::io::ErrorKind;
    match error {
        WriteError::NotReliable => Failure::new(
            "not_reliable",
            "the file cannot be identified reliably, so its tags cannot be edited",
        ),
        WriteError::NothingToWrite => {
            Failure::refused("none", "nothing_to_write", "the change touches no field")
        }
        WriteError::InvalidChange { field, reason } => Failure {
            code: "invalid",
            field: Some(field.as_str()),
            reason: Some(reason_name(*reason)),
            message: "a value was refused".to_owned(),
        },
        WriteError::UnsupportedFormat | WriteError::UnsupportedTag(_) => {
            Failure::new("unsupported", "this file's tags cannot be edited safely")
        }
        WriteError::Unreadable(_) => Failure::new("unreadable", "the file cannot be read as audio"),
        WriteError::ReadOnly | WriteError::FolderNotWritable => {
            Failure::new("read_only", "the file or its folder is read-only")
        }
        WriteError::NoSpace { .. } => Failure::new("no_space", "the drive has no room for a copy"),
        WriteError::Busy => Failure::new("busy", "another write of this file is in progress"),
        WriteError::InUse => Failure::new("in_use", "another program is using the file"),
        WriteError::Stale => Failure::new("stale", "the file changed since it was scanned"),
        WriteError::Io { source, .. } if source.kind() == ErrorKind::NotFound => {
            Failure::new("gone", "the file is no longer there")
        }
        WriteError::Io { .. } | WriteError::Format(_) | WriteError::Replace { .. } => {
            Failure::new("other", "the file could not be written")
        }
        WriteError::VerifyFailed(_) => Failure::new(
            "verify_failed",
            "the written copy did not check out, so the file was left as it was",
        ),
        WriteError::OriginalMissing { .. } => Failure::new(
            "original_missing",
            "the file is missing after a failed replace; its verified copy was kept",
        ),
    }
}

// ---------------------------------------------------------------------------
// The change over IPC

/// One field of a change: `{set: value}` or `{clear: true}`; a field left out is
/// untouched.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDto<T> {
    set: Option<T>,
    clear: Option<bool>,
}

impl<T: Clone> FieldDto<T> {
    fn edit(&self, field: &'static str) -> Result<Edit<T>, Failure> {
        match (&self.set, self.clear) {
            (Some(value), None | Some(false)) => Ok(Edit::Set(value.clone())),
            (None, Some(true)) => Ok(Edit::Clear),
            _ => Err(Failure::refused(
                field,
                "set_or_clear",
                "a field is set or cleared, not both and not neither",
            )),
        }
    }
}

fn edit_of<T: Clone>(
    field: &'static str,
    dto: &Option<FieldDto<T>>,
) -> Result<Option<Edit<T>>, Failure> {
    dto.as_ref().map(|dto| dto.edit(field)).transpose()
}

/// Where a new front cover comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum CoverSourceDto {
    /// The image the cover picker kept, by token.
    File { token: String },
    /// The image in the file's own folder (V2-D30's names).
    Folder,
}

/// The change to one file, mirroring `TagChange` (camelCase).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagChangeDto {
    title: Option<FieldDto<String>>,
    artists: Option<FieldDto<Vec<String>>>,
    album: Option<FieldDto<String>>,
    album_artist: Option<FieldDto<String>>,
    track_number: Option<FieldDto<u32>>,
    track_total: Option<FieldDto<u32>>,
    disc_number: Option<FieldDto<u32>>,
    disc_total: Option<FieldDto<u32>>,
    year: Option<FieldDto<String>>,
    genres: Option<FieldDto<Vec<String>>>,
    composer: Option<FieldDto<String>>,
    compilation: Option<FieldDto<bool>>,
    comment: Option<FieldDto<String>>,
    front_cover: Option<FieldDto<CoverSourceDto>>,
}

impl TagChangeDto {
    /// The `TagChange` this means. `cover` supplies the image of a new front
    /// cover; it is not called for any other change.
    pub fn to_change(
        &self,
        cover: &mut dyn FnMut(&CoverSourceDto) -> Result<CoverImage, Failure>,
    ) -> Result<TagChange, Failure> {
        let front_cover = match edit_of("front_cover", &self.front_cover)? {
            None => None,
            Some(Edit::Clear) => Some(Edit::Clear),
            Some(Edit::Set(source)) => Some(Edit::Set(cover(&source)?)),
        };
        Ok(TagChange {
            title: edit_of("title", &self.title)?,
            artists: edit_of("artists", &self.artists)?,
            album: edit_of("album", &self.album)?,
            album_artist: edit_of("album_artist", &self.album_artist)?,
            track_number: edit_of("track_number", &self.track_number)?,
            track_total: edit_of("track_total", &self.track_total)?,
            disc_number: edit_of("disc_number", &self.disc_number)?,
            disc_total: edit_of("disc_total", &self.disc_total)?,
            year: edit_of("year", &self.year)?,
            genres: edit_of("genres", &self.genres)?,
            composer: edit_of("composer", &self.composer)?,
            compilation: edit_of("compilation", &self.compilation)?,
            comment: edit_of("comment", &self.comment)?,
            front_cover,
        })
    }
}

/// One file of a job: its track ref and its change.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditDto {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    pub change: TagChangeDto,
}

// ---------------------------------------------------------------------------
// The picked covers

/// An image the cover picker kept: its bytes are read and checked at pick time,
/// so the file changing afterwards changes nothing.
#[derive(Debug)]
pub struct PickedCover {
    pub mime: CoverMime,
    pub data: Vec<u8>,
}

/// What the cover picker answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PickedCoverDto {
    /// Opaque; the change names the image by it.
    pub token: String,
    pub mime: &'static str,
    pub size: u64,
    /// A small JPEG as a data URL for the editor; the image itself is never sent.
    pub preview: Option<String>,
}

/// Why a file's bytes are not a usable cover, or `None` and its MIME type.
fn sniff(bytes: &[u8]) -> Option<CoverMime> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(CoverMime::Jpeg)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(CoverMime::Png)
    } else {
        None
    }
}

fn mime_name(mime: CoverMime) -> &'static str {
    match mime {
        CoverMime::Jpeg => "image/jpeg",
        CoverMime::Png => "image/png",
    }
}

/// The preview data URL of image bytes, or `None` when they do not decode.
fn preview_of(bytes: &[u8]) -> Option<String> {
    let jpeg = crate::local_art::render(bytes, PREVIEW_SIDE).ok()?;
    Some(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(jpeg)
    ))
}

/// The native image dialog (JPEG and PNG). The app shows it through the dialog
/// plugin, called from Rust; tests answer with a fixed choice.
pub trait ImagePicker: Send + Sync {
    fn pick_image(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<PathBuf>> + Send + '_>>;
}

// ---------------------------------------------------------------------------
// State

/// A copy a failed write kept, which *Restore* can put back (V2-D33).
#[derive(Debug, Clone)]
struct KeptCopy {
    original: PathBuf,
    copy: PathBuf,
    location: LocationKey,
}

/// What the editor remembers between calls: the picked covers and the copies
/// kept by writes that lost their original. Memory only: after a restart the
/// scan still keeps the copy (`LeftoverKept`), but *Restore* is no longer offered.
#[derive(Default)]
pub struct TagEditing {
    covers: Mutex<Vec<(String, Arc<PickedCover>)>>,
    kept: Mutex<HashMap<String, KeptCopy>>,
    sequence: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl TagEditing {
    /// Keeps a picked image and returns its token. The oldest image is dropped
    /// when more than [`COVER_SLOTS`] are kept.
    pub fn keep_cover(&self, cover: PickedCover) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let token = format!(
            "cover-{}-{nanos:x}",
            self.sequence.fetch_add(1, Ordering::SeqCst)
        );
        let mut covers = lock(&self.covers);
        covers.push((token.clone(), Arc::new(cover)));
        while covers.len() > COVER_SLOTS {
            covers.remove(0);
        }
        token
    }

    fn cover(&self, token: &str) -> Option<Arc<PickedCover>> {
        lock(&self.covers)
            .iter()
            .find(|(kept, _)| kept == token)
            .map(|(_, cover)| Arc::clone(cover))
    }

    /// Checks a job's request and takes what it needs from the state: the job
    /// id, the files (each once, each a Local track) and every cover token, which
    /// must still be kept. Nothing is written.
    pub fn prepare(&self, job: String, edits: Vec<EditDto>) -> Result<Prepared, Failure> {
        if job.is_empty() || job.chars().count() > JOB_ID_MAX {
            return Err(Failure::new("invalid_job", "the job needs an id"));
        }
        if edits.is_empty() {
            return Err(Failure::new("no_edits", "there is nothing to save"));
        }
        if edits.len() > JOB_MAX_EDITS {
            return Err(Failure::new("too_many", "too many files in one job"));
        }
        let mut seen = std::collections::HashSet::new();
        let mut covers = HashMap::new();
        for edit in &edits {
            if edit.track.source() != LOCAL_SOURCE_KEY {
                return Err(Failure::new(
                    "not_local",
                    "only local files have tags to edit",
                ));
            }
            if !seen.insert(edit.track.as_str().to_owned()) {
                return Err(Failure::new("duplicate", "a file is named twice"));
            }
            // The structure is checked here; the image is resolved per file.
            let mut tokens = Vec::new();
            edit.change.to_change(&mut |source| {
                if let CoverSourceDto::File { token } = source {
                    tokens.push(token.clone());
                }
                Ok(CoverImage {
                    mime: CoverMime::Jpeg,
                    data: Vec::new(),
                })
            })?;
            for token in tokens {
                let cover = self.cover(&token).ok_or_else(|| {
                    Failure::new(
                        "cover_expired",
                        "the picked image is no longer kept: pick it again",
                    )
                })?;
                covers.insert(token, cover);
            }
        }
        Ok(Prepared { job, edits, covers })
    }

    fn keep_copy(&self, track: &TrackRef, kept: KeptCopy) {
        lock(&self.kept).insert(track.as_str().to_owned(), kept);
    }

    fn kept_copy(&self, track: &TrackRef) -> Option<KeptCopy> {
        lock(&self.kept).get(track.as_str()).cloned()
    }

    fn forget_copy(&self, track: &TrackRef) {
        lock(&self.kept).remove(track.as_str());
    }

    /// Whether *Restore* is offered for `track`.
    pub fn restorable(&self, track: &TrackRef) -> bool {
        lock(&self.kept).contains_key(track.as_str())
    }
}

/// A checked job request.
#[derive(Debug)]
pub struct Prepared {
    pub job: String,
    edits: Vec<EditDto>,
    covers: HashMap<String, Arc<PickedCover>>,
}

// ---------------------------------------------------------------------------
// The file of a track

/// What the editor works with.
pub struct Env {
    pub index: Arc<Index>,
    pub catalog: Arc<LocalLibrary>,
}

/// A track's primary copy, found.
struct Resolved {
    key: AudioKey,
    location: LocationKey,
    path: PathBuf,
    album: Option<AlbumRef>,
}

/// The primary copy of `track` as a file, or the code of why it is not one. The
/// path comes from the volume's mount point now; asks the OS, so blocking only.
fn resolve(env: &Env, track: &TrackRef) -> Result<Resolved, &'static str> {
    if track.source() != LOCAL_SOURCE_KEY {
        return Err("not_found");
    }
    let key = AudioKey::from_id(track.id()).map_err(|_| "not_found")?;
    let found = env
        .index
        .track(track)
        .map_err(|_| "unavailable")?
        .ok_or("not_found")?;
    let copy = found
        .locations
        .iter()
        .find(|location| location.primary)
        .or_else(|| found.locations.first())
        .ok_or("not_found")?;
    let path = env
        .catalog
        .catalog
        .location_path(copy)
        .ok_or("drive_away")?;
    if !path.is_file() {
        return Err("file_gone");
    }
    Ok(Resolved {
        key,
        location: LocationKey {
            root: copy.root.clone(),
            relative_path: copy.relative_path.clone(),
        },
        path,
        album: copy.album.clone(),
    })
}

fn album_of(env: &Env, track: &TrackRef) -> Option<AlbumRef> {
    let found = env.index.track(track).ok().flatten()?;
    let copy = found
        .locations
        .iter()
        .find(|location| location.primary)
        .or_else(|| found.locations.first())?;
    copy.album.clone()
}

// ---------------------------------------------------------------------------
// Reading

/// The values the editor shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TagValuesDto {
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    /// `2019` or `2019-05-01`.
    pub year: Option<String>,
    pub genres: Vec<String>,
    pub composer: Option<String>,
    pub compilation: bool,
    pub comment: Option<String>,
}

/// The embedded front cover of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoverDto {
    pub art: ArtRef,
    pub size: u64,
    /// A small JPEG as a data URL, drawn from the file's own picture (the index
    /// may have chosen the folder image for the same track).
    pub preview: Option<String>,
}

/// One track of `local_tags_read`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalTagsDto {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    pub file_name: Option<String>,
    /// `flac`, `mp3`, `m4a` or `ogg`; null for a file the editor does not write.
    pub format: Option<&'static str>,
    pub editable: bool,
    /// Why `editable` is false: `meta_key` or `unsupported_format`.
    pub reason: Option<&'static str>,
    /// Why the file was not read: `not_found`, `unavailable`, `drive_away`,
    /// `file_gone` or `unreadable`.
    pub error: Option<&'static str>,
    pub tags: Option<TagValuesDto>,
    pub cover: Option<CoverDto>,
}

impl LocalTagsDto {
    fn failed(track: &TrackRef, error: &'static str) -> Self {
        Self {
            track: track.clone(),
            file_name: None,
            format: None,
            editable: false,
            reason: None,
            error: Some(error),
            tags: None,
            cover: None,
        }
    }
}

/// The full tag set of each track, read from the files (V2-D29: not the index).
/// A track that cannot be read is an entry with an `error`, never a failed call.
/// Blocking.
pub fn read_tags(env: &Env, refs: &[TrackRef]) -> Vec<LocalTagsDto> {
    let mut previews: HashMap<ArtRef, Option<String>> = HashMap::new();
    refs.iter()
        .map(|track| read_one(env, track, &mut previews))
        .collect()
}

fn read_one(
    env: &Env,
    track: &TrackRef,
    previews: &mut HashMap<ArtRef, Option<String>>,
) -> LocalTagsDto {
    let resolved = match resolve(env, track) {
        Ok(resolved) => resolved,
        Err(code) => return LocalTagsDto::failed(track, code),
    };
    let format = tag_write::writable_format(&resolved.path);
    let (editable, reason) = if matches!(resolved.key, AudioKey::Meta(_)) {
        (false, Some("meta_key"))
    } else if format.is_none() {
        (false, Some("unsupported_format"))
    } else {
        (true, None)
    };
    let file_name = resolved
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let read = match tags::read_editable(&resolved.path) {
        Ok(read) => read,
        // The file is there but its tags cannot be read: the entry keeps what is
        // known of it (a damaged file is a `meta:` one, which says why it is not
        // editable).
        Err(_) => {
            return LocalTagsDto {
                file_name,
                format,
                editable: false,
                reason,
                ..LocalTagsDto::failed(track, "unreadable")
            }
        }
    };
    let cover = read.cover.as_ref().map(|cover| {
        let art = tags::art_ref(&cover.data);
        let preview = previews
            .entry(art.clone())
            .or_insert_with(|| preview_of(&cover.data))
            .clone();
        CoverDto {
            art,
            size: u64::try_from(cover.data.len()).unwrap_or(u64::MAX),
            preview,
        }
    });
    let year = read
        .date
        .or_else(|| read.tags.year.map(|year| format!("{year:04}")));
    LocalTagsDto {
        track: track.clone(),
        file_name,
        format,
        editable,
        reason,
        error: None,
        tags: Some(TagValuesDto {
            title: read.tags.title,
            artists: read.tags.artists,
            album: read.tags.album,
            album_artist: read.tags.album_artist,
            track_number: read.tags.track_number,
            track_total: read.tags.track_total,
            disc_number: read.tags.disc_number,
            disc_total: read.tags.disc_total,
            year,
            genres: read.tags.genres,
            composer: read.composer,
            compilation: read.tags.compilation,
            comment: read.comment,
        }),
        cover,
    }
}

// ---------------------------------------------------------------------------
// Picking a cover

/// Reads and checks the image the user picked: JPEG or PNG by its bytes, at most
/// [`COVER_MAX_BYTES`], and one that decodes. Blocking.
pub fn load_cover(path: &Path) -> Result<(PickedCover, Option<String>), Failure> {
    let metadata = fs::metadata(path)
        .map_err(|_| Failure::new("cover_unreadable", "the image cannot be read"))?;
    if metadata.len() > COVER_MAX_BYTES {
        return Err(Failure::new(
            "cover_too_large",
            "the image is too large to embed",
        ));
    }
    let data =
        fs::read(path).map_err(|_| Failure::new("cover_unreadable", "the image cannot be read"))?;
    let mime = sniff(&data)
        .ok_or_else(|| Failure::new("cover_not_image", "the image must be a JPEG or a PNG file"))?;
    let preview = preview_of(&data);
    if preview.is_none() {
        return Err(Failure::new("cover_unreadable", "the image cannot be read"));
    }
    Ok((PickedCover { mime, data }, preview))
}

/// `local_tags_pick_cover`: shows the dialog, checks the image and keeps it.
/// `None` when the dialog was cancelled.
pub async fn pick_cover(
    picker: &dyn ImagePicker,
    state: Arc<TagEditing>,
) -> Result<Option<PickedCoverDto>, String> {
    let Some(path) = picker.pick_image().await else {
        return Ok(None);
    };
    let loaded = super::local::blocking(move || load_cover(&path)).await?;
    let (cover, preview) = loaded.map_err(Failure::into_error)?;
    let (mime, size) = (
        mime_name(cover.mime),
        u64::try_from(cover.data.len()).unwrap_or(u64::MAX),
    );
    let token = state.keep_cover(cover);
    Ok(Some(PickedCoverDto {
        token,
        mime,
        size,
        preview,
    }))
}

/// The image in the folder of a file (V2-D30's names), as a cover.
fn folder_image(dir: Option<&Path>) -> Result<CoverImage, Failure> {
    let missing = || {
        Failure::refused(
            "front_cover",
            "no_folder_image",
            "the file's folder has no cover image",
        )
    };
    let image = dir.and_then(tags::folder_cover).ok_or_else(missing)?;
    let metadata = fs::metadata(&image).map_err(|_| missing())?;
    if metadata.len() > COVER_MAX_BYTES {
        return Err(Failure::refused(
            "front_cover",
            "cover_too_large",
            "the folder image is too large to embed",
        ));
    }
    let data = fs::read(&image).map_err(|_| missing())?;
    let mime = sniff(&data).ok_or_else(|| {
        Failure::refused(
            "front_cover",
            "cover_not_that_format",
            "the folder image is not a JPEG or a PNG file",
        )
    })?;
    Ok(CoverImage { mime, data })
}

// ---------------------------------------------------------------------------
// The job

/// What a job needs besides its files.
pub struct JobEnv {
    pub env: Env,
    /// `library.db`, for the favorites; `None` while it is not open.
    pub library: Option<Arc<LibraryFile>>,
    pub prefer_folder_art: bool,
    pub policy: WritePolicy,
}

/// One `local_tags_progress` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressDto {
    pub job: String,
    pub done: u32,
    pub total: u32,
    /// The job is waiting for a running scan to end before it writes.
    pub waiting: bool,
}

/// What a job tells the app while it runs. The app emits Tauri events; the tests
/// record them.
pub trait JobEvents: Send + Sync {
    fn progress(&self, progress: &ProgressDto);
    /// A favorite moved from `from` to `to` (`kind` is `album` or `artist`).
    fn favorite_moved(&self, kind: &str, from: &str, to: &str);
    /// A folder to scan again: a file was written but its row could not be.
    fn rescan(&self, root: &LibraryRoot);
    /// The job is over and the index changed.
    fn finished(&self);
}

/// A file that failed, with what the UI needs to offer a way on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FailedDto {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    #[serde(flatten)]
    pub failure: Failure,
    /// *Restore* is offered (`original_missing`).
    pub restorable: bool,
}

/// A favorite moved to the ref its tracks now belong to (V2-D12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FavoriteMoveDto {
    pub kind: &'static str,
    pub from: String,
    pub to: String,
}

/// An album whose ref changed because an edited file now groups elsewhere; a page
/// that shows the old one follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlbumMoveDto {
    pub from: AlbumRef,
    pub to: AlbumRef,
}

/// The result of a job.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalTagsReportDto {
    pub job: String,
    pub saved: Vec<TrackRef>,
    pub failed: Vec<FailedDto>,
    pub favorites_moved: Vec<FavoriteMoveDto>,
    pub album_moves: Vec<AlbumMoveDto>,
}

/// Runs a job: the files one by one, in order, each through the atomic write path
/// and then into the index, with a progress event after each; then the
/// favorites. Holds `claim` until it returns. Blocking, on a plain thread.
pub fn run_job(
    job_env: &JobEnv,
    state: &TagEditing,
    events: &dyn JobEvents,
    claim: WriteClaim,
    prepared: Prepared,
) -> LocalTagsReportDto {
    let Prepared { job, edits, covers } = prepared;
    let total = u32::try_from(edits.len()).unwrap_or(u32::MAX);
    let progress = |done: u32, waiting: bool| {
        events.progress(&ProgressDto {
            job: job.clone(),
            done,
            total,
            waiting,
        });
    };
    if claim.scan_running() {
        progress(0, true);
        claim.wait_for_scan();
    }
    progress(0, false);

    let mut report = LocalTagsReportDto {
        job: job.clone(),
        saved: Vec::new(),
        failed: Vec::new(),
        favorites_moved: Vec::new(),
        album_moves: Vec::new(),
    };
    for (position, edit) in edits.iter().enumerate() {
        match write_one(job_env, state, events, &covers, edit) {
            Ok(album_move) => {
                report.saved.push(edit.track.clone());
                if let Some(album_move) = album_move {
                    if !report.album_moves.contains(&album_move) {
                        report.album_moves.push(album_move);
                    }
                }
            }
            Err(failure) => report.failed.push(FailedDto {
                restorable: state.restorable(&edit.track),
                track: edit.track.clone(),
                failure,
            }),
        }
        progress(u32::try_from(position + 1).unwrap_or(u32::MAX), false);
    }
    if !report.saved.is_empty() {
        report.favorites_moved = move_favorites(job_env, events);
    }
    events.finished();
    drop(claim);
    report
}

/// Moves the favorites whose album or artist the edits made stale, in one
/// transaction (V2-D12), and tells the app.
fn move_favorites(job_env: &JobEnv, events: &dyn JobEvents) -> Vec<FavoriteMoveDto> {
    let Some(library) = &job_env.library else {
        return Vec::new();
    };
    match favorites::move_after_edit(library, &job_env.env.index) {
        Ok(moved) => moved
            .into_iter()
            .map(|moved| {
                events.favorite_moved(moved.kind, &moved.from, &moved.to);
                FavoriteMoveDto {
                    kind: moved.kind,
                    from: moved.from,
                    to: moved.to,
                }
            })
            .collect(),
        Err(error) => {
            tracing::warn!("the favorites of edited files could not be moved: {error}");
            Vec::new()
        }
    }
}

/// Writes one file and records it. `Ok` carries the album move the edit caused.
fn write_one(
    job_env: &JobEnv,
    state: &TagEditing,
    events: &dyn JobEvents,
    covers: &HashMap<String, Arc<PickedCover>>,
    edit: &EditDto,
) -> Result<Option<AlbumMoveDto>, Failure> {
    let env = &job_env.env;
    let resolved = resolve(env, &edit.track).map_err(|code| match code {
        "drive_away" => Failure::new(
            "drive_away",
            "the drive that holds the file is not connected",
        ),
        "file_gone" => Failure::new("gone", "the file is no longer there"),
        _ => Failure::new("not_found", "the file is not in the library"),
    })?;
    let change = edit.change.to_change(&mut |source| match source {
        CoverSourceDto::File { token } => covers
            .get(token)
            .map(|cover| CoverImage {
                mime: cover.mime,
                data: cover.data.clone(),
            })
            .ok_or_else(|| {
                Failure::refused(
                    "front_cover",
                    "cover_expired",
                    "the picked image is not kept",
                )
            }),
        CoverSourceDto::Folder => folder_image(resolved.path.parent()),
    })?;
    let written =
        tag_write::write_tags_with(&resolved.path, &change, &resolved.key, &job_env.policy);
    let report = match written {
        Ok(report) => report,
        Err(error) => {
            if let WriteError::OriginalMissing { copy } = &error {
                state.keep_copy(
                    &edit.track,
                    KeptCopy {
                        original: resolved.path.clone(),
                        copy: copy.clone(),
                        location: resolved.location.clone(),
                    },
                );
            }
            return Err(failure_of(&error));
        }
    };
    if let Err(error) = tag_write::record_in_index(
        &env.index,
        &resolved.location,
        &resolved.path,
        &report,
        job_env.prefer_folder_art,
    ) {
        // The file is written; the next scan of its folder reads it.
        tracing::warn!("a written file's index row could not be updated: {error}");
        events.rescan(&resolved.location.root);
    }
    let after = album_of(env, &edit.track);
    Ok(match (resolved.album, after) {
        (Some(from), Some(to)) if from != to => Some(AlbumMoveDto { from, to }),
        _ => None,
    })
}

// ---------------------------------------------------------------------------
// Restore

/// What *Restore* did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestoredDto {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    pub favorites_moved: Vec<FavoriteMoveDto>,
}

/// Puts the copy a failed write kept back under the original's name (V2-D33).
/// The name must still be free: it is taken first with an empty placeholder
/// (`create_new`, which never replaces a file), and only that placeholder is
/// replaced by the rename, so a file the user put there meanwhile is never
/// overwritten. Then the file is recorded in the index like a write. Holds
/// `claim`. Blocking, on a plain thread.
pub fn restore(
    job_env: &JobEnv,
    state: &TagEditing,
    events: &dyn JobEvents,
    claim: WriteClaim,
    track: &TrackRef,
) -> Result<RestoredDto, Failure> {
    let kept = state.kept_copy(track).ok_or_else(|| {
        Failure::new(
            "not_restorable",
            "there is no kept copy to restore for this file",
        )
    })?;
    if claim.scan_running() {
        claim.wait_for_scan();
    }
    if !kept.copy.is_file() {
        state.forget_copy(track);
        return Err(Failure::new(
            "not_restorable",
            "the kept copy is no longer there",
        ));
    }
    let placeholder = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&kept.original);
    match placeholder {
        Ok(file) => drop(file),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(Failure::new(
                "original_exists",
                "a file with the original's name is there now, so nothing was replaced",
            ));
        }
        Err(_) => {
            return Err(Failure::new("other", "the original's name cannot be taken"));
        }
    }
    if fs::rename(&kept.copy, &kept.original).is_err() {
        let _ = fs::remove_file(&kept.original);
        return Err(Failure::new("other", "the copy could not be renamed"));
    }
    state.forget_copy(track);
    let env = &job_env.env;
    if let Err(error) = tag_write::record_file_in_index(
        &env.index,
        &kept.location,
        &kept.original,
        job_env.prefer_folder_art,
    ) {
        tracing::warn!("a restored file's index row could not be updated: {error}");
        events.rescan(&kept.location.root);
    }
    let favorites_moved = move_favorites(job_env, events);
    events.finished();
    drop(claim);
    Ok(RestoredDto {
        track: track.clone(),
        favorites_moved,
    })
}

#[cfg(test)]
mod tests;
