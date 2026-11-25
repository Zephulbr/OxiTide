//! The scanner: brings `local.db` in step with the library folders (V2-D7,
//! V2-D8).
//!
//! One blocking call, [`scan`], walks the roots and does nothing else: it owns
//! no thread, sets no OS priority and watches nothing. The app task that hosts
//! it decides where and how often it runs.
//!
//! # What a scan does
//!
//! Per root, in order:
//!
//! - A volume the OS cannot find marks the root's locations unavailable and
//!   touches nothing else (V2-D7). A root whose folder cannot be listed is
//!   treated the same way: nothing is removed.
//! - A present root is walked. No symlink, junction or other reparse point is
//!   followed; hidden and system entries are skipped. Only the 2.0 formats are
//!   library files (V2-D9).
//! - The walk reads each directory once. Every audio file is checked against
//!   the index by size and modification time; a match whose key is known is
//!   not opened at all. A folder image is looked for once more per directory,
//!   and only when a changed file in it needs art.
//! - A new or changed file gets its tags and its embedded cover in one parse,
//!   then its art, then a location in a burst transaction. A native FLAC whose
//!   STREAMINFO MD5 gives the key for free gets its key and track in the same
//!   pass, so the library appears while the walk is still running (V2-D8,
//!   "first tracks listed").
//! - A second pass computes the remaining keys (one full read each) and
//!   attaches them in bursts. A file the demuxer cannot read to the end gets a
//!   `meta:` key from its tags (V2-D32) and is reported as unreliable.
//! - A location that was indexed under a fully walked root and whose file is
//!   no longer there is removed. A location is never removed because a read
//!   failed: only a successful directory listing proves a file gone.
//!
//! # Memory
//!
//! A burst holds at most [`ScanOptions::burst_size`] pending locations: their
//! tag fields and one already-hashed art ref each. Cover bytes are hashed and
//! dropped one file at a time, and a folder image is read at most once per
//! directory. The second pass keeps only the path, the format, the duration and
//! the three strings the `meta:` fallback hashes per file needing a key.
//!
//! # Writes to a library folder
//!
//! None, except deleting a leftover `.<name>.oxitide-tmp` file that a crashed
//! tag write left behind (V2-D33), and only when `<name>` itself is confirmed
//! to exist beside it: a copy whose original is missing (or whose original
//! cannot be looked at) may be the only copy of the file, so it is kept and
//! reported as [`FailureKind::LeftoverKept`]. A copy that a write of this
//! process is filling is left alone. Audio files are opened read-only.

mod artwork;
mod files;
mod walk;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxitide_core::AudioFormat;

use crate::audio_key::{AudioKey, AudioKeyError};
use crate::index::Index;
use crate::index::{IndexedPath, KeyedLocation, LocationArt, LocationKey, NewLocation};
use crate::tags::{Cover, FileTags};
use crate::volume::{LibraryRoot, VolumeLookup};

use artwork::FolderArtCache;
pub use files::{EntryKind, FileStamp, ScanEntry, ScanFiles, SystemFiles};

// The tag write path (V2-D33) chooses a location's art and names its copies
// by the scanner's rules.
pub(crate) use artwork::{choose_located as choose_located_art, FolderArtCache as FolderArts};
#[cfg(test)]
pub(crate) use walk::leftover_temp;
pub(crate) use walk::TEMP_SUFFIX;

/// Files per index transaction.
///
/// 128 keeps the first burst (and so the first tracks listed) well under a
/// second while amortising one commit over many files. It also bounds the
/// pending tags of a first scan; a 20,000-file library with 500 KB covers
/// never holds more than one cover at a time, because covers are hashed as
/// they are read.
pub const DEFAULT_BURST_SIZE: usize = 128;

/// How many files may pass between two progress reports during the first pass.
const PROGRESS_EVERY: u64 = 64;

/// What a scan may change about the artwork choice (V2-D30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanOptions {
    /// Prefer a `cover` / `folder` / `front` image over the embedded front
    /// cover. Off by default; V2-D30's setting.
    pub prefer_folder_art: bool,
    /// Files per index transaction; see [`DEFAULT_BURST_SIZE`]. Zero is
    /// treated as one.
    pub burst_size: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            prefer_folder_art: false,
            burst_size: DEFAULT_BURST_SIZE,
        }
    }
}

/// Which pass a progress report belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanPhase {
    /// The walk and tag pass: locations are being listed.
    Tags,
    /// The key pass: remaining audio keys are computed and attached.
    Keys,
}

/// One progress report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    pub phase: ScanPhase,
    /// Files handled so far in this phase.
    pub done: u64,
    /// Files in this phase, or `0` in [`ScanPhase::Tags`] while the walk is
    /// still discovering them.
    pub total: u64,
}

/// Receives progress and decides when the scan stops.
///
/// The scanner asks [`cancelled`](ScanObserver::cancelled) before every file
/// and every root; progress is reported after every burst, at most every
/// [`PROGRESS_EVERY`] files, and once at the end of each pass.
pub trait ScanObserver {
    fn progress(&mut self, progress: ScanProgress);

    /// `true` stops the scan between files. What was written stays (each burst
    /// is one transaction) and the next scan continues from it.
    fn cancelled(&mut self) -> bool {
        false
    }
}

/// An observer that ignores progress and never cancels.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopObserver;

impl ScanObserver for NoopObserver {
    fn progress(&mut self, _progress: ScanProgress) {}
}

/// Why a file was not indexed or keyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The tags or the embedded cover could not be read; the file was skipped
    /// (unless the demuxer also recognises truncated audio, which still gets
    /// the `meta:` key).
    Tags,
    /// The audio key could not be derived; the location stays indexing.
    Key,
    /// The file is indexed but its audio key is the `meta:` fallback: it plays,
    /// but its id changes on a tag edit (V2-D32).
    Unreliable,
    /// The entry's metadata or name could not be used.
    Entry,
    /// A directory could not be listed; nothing under the root was removed.
    Directory,
    /// A leftover temp file could not be deleted.
    Leftover,
    /// A leftover `.<name>.oxitide-tmp` was **kept**: its original `<name>` is
    /// missing or could not be checked, so it may be the only copy of the file
    /// (a tag write that stopped between removing the original and moving the
    /// copy in). The failure's `relative_path` is the copy. It is not counted
    /// in [`ScanReport::failed`], is not indexed and is not renamed: someone
    /// has to decide.
    LeftoverKept,
    /// The index itself failed; the scan stopped there.
    Index,
}

impl FailureKind {
    fn counts_as_failed(self) -> bool {
        matches!(
            self,
            FailureKind::Tags | FailureKind::Key | FailureKind::Entry | FailureKind::Index
        )
    }
}

/// One file or directory a scan could not handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanFailure {
    pub root: LibraryRoot,
    /// Root-relative, forward-slash separated; empty for the root itself.
    pub relative_path: String,
    pub kind: FailureKind,
    pub reason: String,
}

/// What one scan did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Audio files the walk saw.
    pub seen: u64,
    /// Files whose size and modification time matched an indexed location, so
    /// their tags were not read again. A match that is still indexing counts
    /// here too; it is opened only by the key pass.
    pub unchanged: u64,
    /// New locations written.
    pub added: u64,
    /// Existing locations whose size, modification time or tags changed.
    pub updated: u64,
    /// Locations removed because their file is gone.
    pub removed: u64,
    /// Audio keys attached to locations (both passes).
    pub keyed: u64,
    /// Files that could not be indexed or keyed.
    pub failed: u64,
    /// Files indexed with the `meta:` fallback (also listed in `failures`).
    pub unreliable: u64,
    /// Leftover `.<name>.oxitide-tmp` files deleted (V2-D33).
    pub leftovers_removed: u64,
    pub failures: Vec<ScanFailure>,
    /// Roots whose volume is absent, or whose folder could not be listed.
    pub unavailable_roots: Vec<LibraryRoot>,
    /// The walk and tag pass, including the directory walk.
    pub tags_duration: Duration,
    /// The key pass; zero when the scan was cancelled or stopped before it.
    pub keys_duration: Duration,
    /// The observer stopped the scan.
    pub cancelled: bool,
    /// The index itself failed and the scan stopped there; files already
    /// written stay written.
    pub error: Option<String>,
}

/// Brings the index in step with `roots`.
///
/// Blocking. Call it from a blocking context, never from an async runtime
/// thread (the index's writer and reader are blocking too, V2-D23).
pub fn scan(
    index: &Index,
    roots: &[LibraryRoot],
    lookup: &dyn VolumeLookup,
    options: &ScanOptions,
    observer: &mut dyn ScanObserver,
) -> ScanReport {
    scan_with_files(index, roots, lookup, options, observer, &SystemFiles)
}

/// [`scan`] with the file operations replaced.
///
/// The seam exists so tests can count exactly which files a scan opened; the
/// scanner performs no file operation any other way.
pub fn scan_with_files(
    index: &Index,
    roots: &[LibraryRoot],
    lookup: &dyn VolumeLookup,
    options: &ScanOptions,
    observer: &mut dyn ScanObserver,
    files: &dyn ScanFiles,
) -> ScanReport {
    let mut scanner = Scanner {
        index,
        files,
        observer,
        options: *options,
        burst_size: options.burst_size.max(1),
        report: ScanReport::default(),
        art: FolderArtCache::default(),
    };
    scanner.run(roots, lookup);
    scanner.report
}

/// A location waiting for its burst transaction.
struct PendingLocation {
    file: NewLocation,
    /// Whether the path was already indexed, for the added/updated counts.
    existed: bool,
    /// A key computed in the tag pass (a FLAC's free STREAMINFO MD5, or its
    /// `meta:` fallback).
    key: Option<AudioKey>,
    /// Why a `meta:` key was used, when it was.
    unreliable: Option<String>,
    /// The record for the key pass, for a file whose key is not free.
    key_record: Option<PendingKey>,
    /// When the file counts as added, in Unix seconds (`FileStamp::added_seconds`). The
    /// index keeps the first value it is given for a location (M6 T44).
    added: i64,
}

/// A file whose key the key pass has to compute.
struct PendingKey {
    location: LocationKey,
    path: PathBuf,
    /// `None` for a location an earlier scan wrote without a key (a cancelled
    /// or failed key pass): its tags are read again when the key is computed,
    /// because the location row does not store the track format.
    meta: Option<KeyMeta>,
}

/// What the key pass needs from a file's tags.
struct KeyMeta {
    format: AudioFormat,
    duration: Duration,
    title: String,
    artist: String,
    album: String,
}

impl KeyMeta {
    fn from_tags(tags: &FileTags) -> Self {
        Self {
            format: tags.format.clone(),
            duration: tags.duration,
            title: tags.title.clone().unwrap_or_default(),
            artist: tags.artist.clone().unwrap_or_default(),
            album: tags.album.clone().unwrap_or_default(),
        }
    }

    /// The `KeyedLocation` the write path takes. It reads only the format and
    /// the duration from the tags: the location's own tag fields are already
    /// indexed.
    fn into_keyed(self, location: LocationKey, key: AudioKey) -> KeyedLocation {
        KeyedLocation {
            location,
            key,
            tags: FileTags {
                format: self.format,
                duration: self.duration,
                ..FileTags::default()
            },
        }
    }
}

/// One keyed location of a burst, with the unreliable notice it may carry.
struct KeyedBatchItem {
    file: KeyedLocation,
    unreliable: Option<String>,
}

/// The two lists the tag pass fills: locations waiting for their burst
/// transaction, and files whose keys the second pass has to compute.
#[derive(Default)]
struct Bursts {
    locations: Vec<PendingLocation>,
    keys: Vec<PendingKey>,
    /// Unchanged locations that predate `added_at`: their added time, set without
    /// reading the file (M6 T44).
    fills: Vec<(LocationKey, i64)>,
}

struct Scanner<'a> {
    index: &'a Index,
    files: &'a dyn ScanFiles,
    observer: &'a mut dyn ScanObserver,
    options: ScanOptions,
    burst_size: usize,
    report: ScanReport,
    art: FolderArtCache,
}

impl Scanner<'_> {
    fn run(&mut self, roots: &[LibraryRoot], lookup: &dyn VolumeLookup) {
        let tags_start = Instant::now();
        let mut bursts = Bursts::default();
        let mut visited = HashSet::new();

        for root in roots {
            if self.stopped() {
                break;
            }
            // A root listed twice in the configuration is one root.
            if !visited.insert((root.volume.clone(), root.path_in_volume.clone())) {
                continue;
            }
            if self.observer.cancelled() {
                self.report.cancelled = true;
                break;
            }

            let indexed = match self.index.root_locations(root) {
                Ok(indexed) => indexed,
                Err(error) => {
                    self.abort(error);
                    break;
                }
            };

            let Some(root_dir) = root.resolve(lookup) else {
                self.mark_unavailable(root, &indexed);
                self.report.unavailable_roots.push(root.clone());
                continue;
            };

            let entries = match self.files.read_dir(&root_dir) {
                Ok(entries) => entries,
                Err(error) => {
                    self.fail(
                        root,
                        String::new(),
                        FailureKind::Directory,
                        format!("cannot read the library folder: {error}"),
                    );
                    self.mark_unavailable(root, &indexed);
                    self.report.unavailable_roots.push(root.clone());
                    continue;
                }
            };
            if indexed.iter().any(|location| !location.available) {
                if let Err(error) = self.index.set_root_available(root, true) {
                    self.abort(error);
                    break;
                }
            }

            let existing: HashSet<&str> = indexed
                .iter()
                .map(|location| location.relative_path.as_str())
                .collect();
            let mut seen = HashSet::new();
            let complete = self.walk(root, root_dir, entries, &existing, &mut seen, &mut bursts);
            if self.stopped() {
                break;
            }
            // A cancelled walk drops the partial burst: it is not written, so
            // the next scan reads those files again.
            self.flush_locations(&mut bursts);
            if self.stopped() {
                break;
            }
            if complete {
                self.remove_missing(root, &indexed, &seen);
                if self.stopped() {
                    break;
                }
            }
        }

        self.report.tags_duration = tags_start.elapsed();
        if !self.stopped() {
            self.progress(ScanPhase::Tags, self.report.seen, self.report.seen);
            let keys_start = Instant::now();
            self.pass_keys(bursts.keys);
            self.report.keys_duration = keys_start.elapsed();
        }
    }

    fn stopped(&self) -> bool {
        self.report.error.is_some() || self.report.cancelled
    }

    /// Walks one root. Returns whether every directory was listed; only a
    /// complete walk may remove locations.
    fn walk(
        &mut self,
        root: &LibraryRoot,
        root_dir: PathBuf,
        root_entries: Vec<ScanEntry>,
        existing: &HashSet<&str>,
        seen: &mut HashSet<String>,
        bursts: &mut Bursts,
    ) -> bool {
        let mut stack = vec![(root_dir, String::new(), root_entries)];
        let mut complete = true;

        while let Some((dir, relative_dir, entries)) = stack.pop() {
            for entry in entries {
                if self.observer.cancelled() {
                    self.report.cancelled = true;
                    return false;
                }

                let full = dir.join(&entry.name);

                // A leftover is hidden on Unix by its leading dot, so it is
                // deleted before the hidden filter (V2-D33).
                if entry.kind == EntryKind::File {
                    if let Some(name) = entry.name.to_str() {
                        if let Some(original) = walk::leftover_temp(name) {
                            // The copy of a tag write that is running right
                            // now (in this process) is not a leftover.
                            if !crate::tag_write::is_writing(&dir.join(original)) {
                                self.remove_leftover(
                                    root,
                                    &relative_dir,
                                    name,
                                    &full,
                                    &dir.join(original),
                                );
                            }
                            continue;
                        }
                    }
                }
                if entry.skip {
                    continue;
                }

                let Some(name) = entry.name.to_str() else {
                    let kind = if entry.kind == EntryKind::Directory {
                        FailureKind::Directory
                    } else {
                        FailureKind::Entry
                    };
                    self.fail(
                        root,
                        walk::join_relative(&relative_dir, &entry.name.to_string_lossy()),
                        kind,
                        "the path is not valid Unicode",
                    );
                    continue;
                };
                let relative = walk::join_relative(&relative_dir, name);

                match entry.kind {
                    EntryKind::Directory => match self.files.read_dir(&full) {
                        Ok(children) => stack.push((full, relative, children)),
                        Err(error) => {
                            complete = false;
                            self.fail(
                                root,
                                relative,
                                FailureKind::Directory,
                                format!("cannot read the folder: {error}"),
                            );
                        }
                    },
                    EntryKind::File => {
                        if !walk::is_audio_file(name) {
                            continue;
                        }
                        seen.insert(relative.clone());
                        self.report.seen += 1;
                        self.process_file(root, &full, relative, entry.stamp, existing, bursts);
                        if self.report.error.is_some() {
                            return false;
                        }
                        if self.report.seen.is_multiple_of(PROGRESS_EVERY) {
                            self.progress(ScanPhase::Tags, self.report.seen, 0);
                        }
                    }
                    EntryKind::Link | EntryKind::Other => {}
                }
            }
        }

        if self.observer.cancelled() {
            self.report.cancelled = true;
            return false;
        }
        complete
    }

    fn process_file(
        &mut self,
        root: &LibraryRoot,
        full: &Path,
        relative: String,
        stamp: Option<FileStamp>,
        existing: &HashSet<&str>,
        bursts: &mut Bursts,
    ) {
        let Some(stamp) = stamp else {
            self.fail(
                root,
                relative,
                FailureKind::Entry,
                "cannot read the file's metadata",
            );
            return;
        };
        let location = LocationKey {
            root: root.clone(),
            relative_path: relative.clone(),
        };

        match self.index.unchanged(&location, stamp.size, stamp.mtime) {
            Err(error) => self.abort(error),
            Ok(Some(found)) => {
                self.report.unchanged += 1;
                if !found.has_added_time {
                    bursts.fills.push((location.clone(), stamp.added_seconds()));
                    if bursts.fills.len() >= self.burst_size {
                        self.flush_locations(bursts);
                    }
                }
                if found.track.is_none() {
                    // The tags were indexed by an earlier scan whose key pass
                    // did not finish. The file is opened only in the key pass,
                    // where its key has to be computed anyway.
                    bursts.keys.push(PendingKey {
                        location,
                        path: full.to_path_buf(),
                        meta: None,
                    });
                }
            }
            Ok(None) => {
                let (tags, cover) = match self.files.read_tags_and_cover(full) {
                    Ok(read) => read,
                    Err(tag_error) => {
                        // V2-D32's partly unreadable audio can also defeat the
                        // tag reader: a WAV truncated inside its data chunk
                        // keeps a declared length the tag parser rejects. The
                        // demuxer still recognises it as audio that cannot be
                        // read to the end, so it gets the `meta:` key and is
                        // listed with empty tags (the report says why) instead
                        // of disappearing. Anything else whose tags cannot be
                        // read is skipped.
                        if let Err(AudioKeyError::Incomplete(audio_error)) =
                            self.files.audio_key(full)
                        {
                            let tags = FileTags::default();
                            let art = self.choose_art(full, None);
                            bursts.locations.push(PendingLocation {
                                existed: existing.contains(relative.as_str()),
                                key: Some(AudioKey::meta(tags.duration, "", "", "")),
                                unreliable: Some(format!("{tag_error}; {audio_error}")),
                                key_record: None,
                                added: stamp.added_seconds(),
                                file: NewLocation {
                                    location,
                                    size: stamp.size,
                                    mtime: stamp.mtime,
                                    tags,
                                    art,
                                },
                            });
                            if bursts.locations.len() >= self.burst_size {
                                self.flush_locations(bursts);
                            }
                        } else {
                            self.fail(root, relative, FailureKind::Tags, tag_error.to_string());
                        }
                        return;
                    }
                };
                let art = self.choose_art(full, cover);
                let mut location_entry = PendingLocation {
                    existed: existing.contains(relative.as_str()),
                    key: None,
                    unreliable: None,
                    key_record: None,
                    added: stamp.added_seconds(),
                    file: NewLocation {
                        location: location.clone(),
                        size: stamp.size,
                        mtime: stamp.mtime,
                        tags: tags.clone(),
                        art,
                    },
                };

                if walk::is_flac_file(&relative) {
                    // A native FLAC usually gives its key from the header, so
                    // it is keyed in this pass (V2-D8). A zero-MD5 FLAC pays a
                    // full read here; a damaged one gets the `meta:` fallback.
                    match self.files.audio_key(full) {
                        Ok(key) => location_entry.key = Some(key),
                        Err(AudioKeyError::Incomplete(reason)) => {
                            location_entry.key = Some(AudioKey::meta(
                                tags.duration,
                                tags.title.as_deref().unwrap_or_default(),
                                tags.artist.as_deref().unwrap_or_default(),
                                tags.album.as_deref().unwrap_or_default(),
                            ));
                            location_entry.unreliable = Some(reason);
                        }
                        Err(error) => {
                            // The location stays indexing; the next scan
                            // retries the key.
                            self.fail(root, relative, FailureKind::Key, error.to_string());
                        }
                    }
                } else {
                    location_entry.key_record = Some(PendingKey {
                        location,
                        path: full.to_path_buf(),
                        meta: Some(KeyMeta::from_tags(&tags)),
                    });
                }

                bursts.locations.push(location_entry);
                if bursts.locations.len() >= self.burst_size {
                    self.flush_locations(bursts);
                }
            }
        }
    }

    fn choose_art(&mut self, file: &Path, embedded: Option<Cover>) -> Option<LocationArt> {
        let dir = file.parent().unwrap_or_else(|| Path::new("."));
        let prefer_folder = self.options.prefer_folder_art;
        let folder = if prefer_folder || embedded.is_none() {
            let files = self.files;
            self.art.get(dir, files)
        } else {
            None
        };
        artwork::choose(embedded, folder, prefer_folder)
    }

    /// Writes the pending locations in one transaction, then their free keys
    /// in a second one.
    fn flush_locations(&mut self, bursts: &mut Bursts) {
        if bursts.locations.is_empty() && bursts.fills.is_empty() {
            return;
        }
        let mut times = std::mem::take(&mut bursts.fills);
        let mut files = Vec::with_capacity(bursts.locations.len());
        let mut paths = Vec::with_capacity(bursts.locations.len());
        let mut keyed = Vec::new();
        let mut queue = Vec::new();
        let mut added = 0;
        let mut updated = 0;

        for item in bursts.locations.drain(..) {
            let PendingLocation {
                file,
                existed,
                key,
                unreliable,
                key_record,
                added: added_time,
            } = item;
            times.push((file.location.clone(), added_time));
            paths.push((
                file.location.root.clone(),
                file.location.relative_path.clone(),
            ));
            if existed {
                updated += 1;
            } else {
                added += 1;
            }
            if let Some(key) = key {
                keyed.push(KeyedBatchItem {
                    file: KeyedLocation {
                        location: file.location.clone(),
                        key,
                        tags: file.tags.clone(),
                    },
                    unreliable,
                });
            }
            if let Some(record) = key_record {
                queue.push(record);
            }
            files.push(file);
        }

        let written = if files.is_empty() {
            Ok(())
        } else {
            self.index.add_locations(files)
        };
        // The added times follow the rows they belong to, and come before the keys, so
        // a track that attaches below already finds its location's time (M6 T44).
        let written = written.and_then(|()| self.index.note_added(times).map(|_| ()));
        if let Err(error) = written {
            let reason = error.to_string();
            for (root, relative_path) in paths {
                self.fail(&root, relative_path, FailureKind::Index, reason.clone());
            }
            self.abort(error);
            return;
        }
        self.report.added += added;
        self.report.updated += updated;
        bursts.keys.extend(queue);
        self.flush_keyed(keyed);
        if !self.stopped() {
            self.progress(ScanPhase::Tags, self.report.seen, 0);
        }
    }

    fn flush_keyed(&mut self, items: Vec<KeyedBatchItem>) {
        if items.is_empty() {
            return;
        }
        let files: Vec<KeyedLocation> = items.iter().map(|item| item.file.clone()).collect();
        match self.index.attach_audio_keys(files) {
            Ok(_) => {
                self.report.keyed += u64::try_from(items.len()).unwrap_or(u64::MAX);
                for item in items {
                    if let Some(reason) = item.unreliable {
                        self.report.unreliable += 1;
                        self.fail(
                            &item.file.location.root,
                            item.file.location.relative_path,
                            FailureKind::Unreliable,
                            format!("cannot be identified reliably: {reason}"),
                        );
                    }
                }
            }
            Err(error) => {
                let reason = error.to_string();
                for item in &items {
                    self.fail(
                        &item.file.location.root,
                        item.file.location.relative_path.clone(),
                        FailureKind::Index,
                        reason.clone(),
                    );
                }
                self.abort(error);
            }
        }
    }

    /// The key pass: one full read per file that did not get a free key.
    fn pass_keys(&mut self, keys: Vec<PendingKey>) {
        let total = u64::try_from(keys.len()).unwrap_or(u64::MAX);
        let mut done = 0_u64;
        let mut pending = Vec::new();

        for record in keys {
            if self.observer.cancelled() {
                self.report.cancelled = true;
                return;
            }
            done += 1;
            let PendingKey {
                location,
                path,
                meta,
            } = record;
            let meta = match meta {
                Some(meta) => Some(meta),
                None => match self.files.read_tags_and_cover(&path) {
                    Ok((tags, _)) => Some(KeyMeta::from_tags(&tags)),
                    Err(error) => {
                        self.fail(
                            &location.root,
                            location.relative_path.clone(),
                            FailureKind::Tags,
                            error.to_string(),
                        );
                        None
                    }
                },
            };
            let Some(meta) = meta else {
                continue;
            };
            match self.files.audio_key(&path) {
                Ok(key) => pending.push(KeyedBatchItem {
                    file: meta.into_keyed(location, key),
                    unreliable: None,
                }),
                Err(AudioKeyError::Incomplete(reason)) => {
                    let key = AudioKey::meta(meta.duration, &meta.title, &meta.artist, &meta.album);
                    pending.push(KeyedBatchItem {
                        file: meta.into_keyed(location, key),
                        unreliable: Some(reason),
                    });
                }
                Err(error) => {
                    self.fail(
                        &location.root,
                        location.relative_path,
                        FailureKind::Key,
                        error.to_string(),
                    );
                }
            }
            if pending.len() >= self.burst_size {
                self.flush_keyed(std::mem::take(&mut pending));
                if self.stopped() {
                    return;
                }
                self.progress(ScanPhase::Keys, done, total);
            } else if done.is_multiple_of(PROGRESS_EVERY) {
                self.progress(ScanPhase::Keys, done, total);
            }
        }
        if !pending.is_empty() {
            self.flush_keyed(pending);
        }
        if !self.stopped() {
            self.progress(ScanPhase::Keys, done, total);
        }
    }

    /// Removes every indexed location of a fully walked root that the walk did
    /// not see. The write path removes one location per transaction; a scan
    /// that finds hundreds of deletions pays one commit each.
    fn remove_missing(
        &mut self,
        root: &LibraryRoot,
        indexed: &[IndexedPath],
        seen: &HashSet<String>,
    ) {
        for location in indexed {
            if seen.contains(&location.relative_path) {
                continue;
            }
            if self.observer.cancelled() {
                self.report.cancelled = true;
                return;
            }
            let key = LocationKey {
                root: root.clone(),
                relative_path: location.relative_path.clone(),
            };
            match self.index.remove_location(key) {
                Ok(true) => self.report.removed += 1,
                Ok(false) => {}
                Err(error) => {
                    self.abort(error);
                    return;
                }
            }
        }
    }

    /// Marks a root's locations unavailable when its volume is absent or its
    /// folder cannot be listed. Nothing is removed (V2-D7).
    fn mark_unavailable(&mut self, root: &LibraryRoot, indexed: &[IndexedPath]) {
        if indexed.iter().any(|location| location.available) {
            if let Err(error) = self.index.set_root_available(root, false) {
                self.abort(error);
            }
        }
    }

    /// Deletes a leftover copy, but only when its original is confirmed to
    /// exist: otherwise the copy may be the only copy of the file.
    fn remove_leftover(
        &mut self,
        root: &LibraryRoot,
        relative_dir: &str,
        name: &str,
        full: &Path,
        original: &Path,
    ) {
        let kept = match self.files.exists(original) {
            Ok(true) => None,
            Ok(false) => {
                Some("the original file is missing; this copy may be the only one".to_owned())
            }
            Err(error) => Some(format!(
                "cannot tell whether the original file exists: {error}"
            )),
        };
        if let Some(reason) = kept {
            self.fail(
                root,
                walk::join_relative(relative_dir, name),
                FailureKind::LeftoverKept,
                reason,
            );
            return;
        }
        match self.files.remove_file(full) {
            Ok(()) => self.report.leftovers_removed += 1,
            Err(error) => self.fail(
                root,
                walk::join_relative(relative_dir, name),
                FailureKind::Leftover,
                error.to_string(),
            ),
        }
    }

    fn fail(
        &mut self,
        root: &LibraryRoot,
        relative_path: impl Into<String>,
        kind: FailureKind,
        reason: impl Into<String>,
    ) {
        if kind.counts_as_failed() {
            self.report.failed += 1;
        }
        self.report.failures.push(ScanFailure {
            root: root.clone(),
            relative_path: relative_path.into(),
            kind,
            reason: reason.into(),
        });
    }

    fn abort(&mut self, error: impl std::fmt::Display) {
        self.report.error = Some(error.to_string());
    }

    fn progress(&mut self, phase: ScanPhase, done: u64, total: u64) {
        self.observer.progress(ScanProgress { phase, done, total });
    }
}
