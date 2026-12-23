//! The Local source (V2-D8, V2-D25, V2-D36): the library folders from `[local]`,
//! the index they are scanned into and the catalog that reads it. It is always
//! registered after TIDAL, and it reports `needs_setup` until a folder is added.
//!
//! The source exists before `local.db` is open. Until [`open_library`] attaches
//! the index, its reads answer that the library is still opening.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use oxitide_core::{
    AlbumDetail, AlbumQuery, AlbumRef, AlbumSummary, ArtistDetail, ArtistQuery, ArtistRef,
    ArtistSummary, AudioFormat, FavoriteRefs, Favorites, FolderEntry, GenreHit, Library, Metadata,
    Page, Paged, Playback, Quality, Resolved, Search, SearchHits, Source, SourceActivity,
    SourceError, SourceKey, SourceKind, SourceState, SourceStatus, TrackRef, TrackSummary,
};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::index::{
    ForgetReport, Index, LocalLocation, LocalTrack, OpenStatus, DATABASE_FILE_NAME,
};
use oxitide_local::volume::{
    LibraryRoot, VolumeError, VolumeId, VolumeInfo, VolumeKind, VolumeLookup,
};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use super::scan_host::{
    root_file_counts, root_key, FilesystemScan, HostConfig, RootKey, ScanHost, ScanRunner, Scope,
    POLL_INTERVAL,
};
use super::tag_edit::{ImagePicker, TagEditing};
use super::tag_health::{HealthHost, TagHealth, Timing, STOP_WAIT};
use crate::analysis::{
    AnalysisHost, AnalysisService, LocalAnalysisHost, MeasureCache, PlaybackWatch,
    Timing as AnalysisTiming,
};
use crate::config;
use crate::fetched_art::{
    ArtFetcher, FetchHost, FetchSettings, MusicBrainzCovers, PictureLookup, TidalPictures,
};
use crate::library::favorites::{self, Dangling, Item};
use crate::library::Library as LibraryFile;
use crate::lyrics::LocalLyricsFile;
use crate::mixes::{MixHost, MixService, Timing as MixTiming};
use crate::state::AppState;
use crate::track_flags::TrackFlagsStore;

/// The Local source's name in `get_sources`.
pub const LOCAL_NAME: &str = "Local files";
/// What a read answers until `local.db` is open (V2-M3 T21).
const OPENING: &str = "the local library is still opening";
/// How long an exit waits for the analysis threads: a decode stops at its next buffer.
const ANALYSIS_STOP_WAIT: Duration = Duration::from_secs(1);
/// What a favorite answers until `library.db` is open (V2-D12).
const LIBRARY_OPENING: &str = "the library is still opening";
/// What a favorite answers once `library.db` has been closed.
const LIBRARY_CLOSED: &str = "the library is not open";
/// The message when no library folder's drive is connected.
const NO_DRIVE: &str = "the drives that hold the library folders are not connected";
/// What Local answers once its index was released for removal. This process does not
/// start the scan thread again, so the source needs a restart before it can scan.
const RESTART_FOR_LOCAL: &str = "restart OxiTide to use Local files again";

/// The key every Local ref carries.
pub fn local_key() -> SourceKey {
    SourceKey::new(LOCAL_SOURCE_KEY).expect("the Local source key is a valid source key")
}

/// The catalog that reads the open index. The index itself is shared with the
/// scan host, which writes it, and the catalog, which reads it.
pub struct LocalLibrary {
    pub catalog: LocalCatalog,
}

#[derive(Default)]
struct Opening {
    library: Option<Arc<LocalLibrary>>,
    /// What opening `local.db` had to do, for M4's notice (V2-D31).
    status: Option<OpenStatus>,
    /// Why `local.db` could not be opened at all.
    error: Option<String>,
}

/// One configured library folder, with what the OS and the host last said about
/// it. Everything here is memory: the registry's lock and `get_sources` read it.
#[derive(Clone)]
struct Folder {
    root: LibraryRoot,
    /// Indexed files under the root, as of the last scan or removal.
    files: u64,
    /// Whether the volume was mounted at the last look; `None` before the first.
    present: Option<bool>,
    /// The volume's kind the last time it was mounted; shown while it is absent.
    last_kind: Option<VolumeKind>,
    /// The volume's label the last time it was mounted.
    last_label: Option<String>,
}

/// One library folder as the commands report it (V2-D38).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderView {
    pub root: LibraryRoot,
    /// The folder's absolute path now, or `None` while its volume is absent.
    pub path: Option<PathBuf>,
    /// The volume's label now, else the label stored when the folder was added.
    pub volume_label: Option<String>,
    /// The volume's kind now, else the kind last seen.
    pub kind: Option<VolumeKind>,
    /// Whether the volume is mounted.
    pub present: bool,
    pub files: u64,
}

/// The "USB drive" / "This PC" badge of a library folder (V2-D37).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalBadge {
    Usb,
    ThisPc,
    Unknown,
}

impl LocalBadge {
    fn of(kind: Option<VolumeKind>) -> Self {
        match kind {
            Some(VolumeKind::Removable) => LocalBadge::Usb,
            Some(VolumeKind::Internal) => LocalBadge::ThisPc,
            Some(VolumeKind::Network | VolumeKind::Unknown) | None => LocalBadge::Unknown,
        }
    }
}

/// One library folder for `local_roots` (the `api.ts` `LocalRootDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalRootDto {
    /// Stable for the folder: its volume identity and path inside the volume.
    pub id: String,
    pub path: Option<String>,
    pub volume_label: Option<String>,
    pub badge: LocalBadge,
    pub available: bool,
    /// Indexed files under the folder (a file counts once per folder).
    pub track_count: u64,
    /// The stored id of the folder's drive: folders with the same one share a drive, and
    /// so its mark. What `local_read_beside_playback` takes.
    pub volume_id: String,
    /// The drive is connected and is an external disk that seeks or does not say it is
    /// an SSD (`analysis::rules::can_be_marked`): the folder list offers to read it beside
    /// playback. `false` while it is away (its mark is kept).
    pub drive_markable: bool,
    /// The user marked the drive to be read beside playback (`[local]
    /// read_beside_playback`), whether or not it is connected now.
    pub drive_marked: bool,
}

impl From<FolderView> for LocalRootDto {
    /// Without the drive's class or mark: [`root_rows`] adds them.
    fn from(view: FolderView) -> Self {
        Self {
            id: root_id(&view.root),
            path: view.path.map(|path| path.display().to_string()),
            volume_label: view.volume_label,
            badge: LocalBadge::of(view.kind),
            available: view.present,
            track_count: view.files,
            volume_id: view.root.volume.as_str().to_owned(),
            drive_markable: false,
            drive_marked: false,
        }
    }
}

/// The folders as `local_roots` reports them, with their drive's mark (M6 T51). The class
/// of each connected folder's drive is asked once per call, shared by the folders on it: a
/// storage query (on Windows the drive type, a handle opened with no access rights and one
/// or two property queries; on Linux the mount table and a sysfs walk). An away drive is
/// not asked. Blocking: call it on the blocking pool, never on an async worker or the main
/// thread.
pub fn root_rows(
    views: Vec<FolderView>,
    lookup: &dyn VolumeLookup,
    marked: &[VolumeId],
) -> Vec<LocalRootDto> {
    let mut classes: Vec<(VolumeId, oxitide_local::volume::DriveClass)> = Vec::new();
    views
        .into_iter()
        .map(|view| {
            let volume = view.root.volume.clone();
            let present = view.present;
            let mut row = LocalRootDto::from(view);
            row.drive_marked = marked.contains(&volume);
            if present {
                let class = match classes.iter().find(|(known, _)| *known == volume) {
                    Some((_, class)) => *class,
                    None => {
                        let class = lookup.drive_class(&volume);
                        classes.push((volume, class));
                        class
                    }
                };
                row.drive_markable = crate::analysis::rules::can_be_marked(class);
            }
            row
        })
        .collect()
}

/// What "Forget missing tracks" took out: the index's locations and tracks, and the
/// Local favorites and OxiTide playlist entries removed as dangling (zero unless that
/// was asked for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LocalForgetDto {
    pub locations: u64,
    pub tracks: u64,
    pub favorites: u64,
    pub playlist_entries: u64,
}

impl From<ForgetReport> for LocalForgetDto {
    fn from(report: ForgetReport) -> Self {
        Self {
            locations: u64::try_from(report.locations).unwrap_or(u64::MAX),
            tracks: u64::try_from(report.tracks).unwrap_or(u64::MAX),
            favorites: 0,
            playlist_entries: 0,
        }
    }
}

/// A folder change in progress. Dropping it lets the next change start.
pub struct FolderChange<'a> {
    flag: &'a AtomicBool,
}

impl Drop for FolderChange<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// What the Local source knows of `library.db`, for its favorites (V2-D12). It holds
/// a weak handle: `AppState` owns the library, so once that lets go, the favorites
/// answer that the library is not open, and the library's files are free.
#[derive(Default)]
enum FavoritesSlot {
    /// The startup open has not finished.
    #[default]
    Opening,
    Attached(Weak<LibraryFile>),
    /// The open failed, with the reason.
    Failed(String),
}

/// The Local source.
pub struct LocalSource {
    key: SourceKey,
    lookup: Arc<dyn VolumeLookup + Send + Sync>,
    opening: RwLock<Opening>,
    favorites: RwLock<FavoritesSlot>,
    folders: RwLock<Vec<Folder>>,
    /// A folder change is in progress; see [`LocalSource::begin_folder_change`].
    changing: AtomicBool,
    activity: Mutex<SourceActivity>,
    prefer_folder_art: AtomicBool,
    host: OnceLock<ScanHost>,
    /// The tag editor's picked covers and kept copies (V2-D39).
    tag_editing: Arc<TagEditing>,
    /// Where a read notes the explicit flags of the rows it returns (see
    /// [`LocalSource::set_flags`]).
    flags: OnceLock<Arc<TrackFlagsStore>>,
    /// The tag-health recompute (V2-D40); attached once at startup.
    health: OnceLock<TagHealth>,
    /// The local mixes' cache and recompute (V2-D15, M6 T44); attached once at startup.
    mixes: OnceLock<MixService>,
    /// The stored AutoMix measures the engine asks for (V2-D28, M6 T43). Made with the
    /// source, before the engine: `build_player` hands it to the engine.
    measures: Arc<MeasureCache>,
    /// What the engine's events say about playback, for the analysis and the cache.
    watch: PlaybackWatch,
    /// The background analysis; attached once at startup.
    analysis: OnceLock<AnalysisService>,
    /// The looked-up pictures' job (V2-D44); attached once at startup.
    fetcher: OnceLock<ArtFetcher>,
}

impl LocalSource {
    /// A source whose library is not open yet. `lookup` answers which volumes
    /// are mounted; tests pass a fake.
    pub fn new(lookup: Arc<dyn VolumeLookup + Send + Sync>) -> Self {
        Self {
            key: local_key(),
            lookup,
            opening: RwLock::new(Opening::default()),
            favorites: RwLock::new(FavoritesSlot::default()),
            folders: RwLock::new(Vec::new()),
            changing: AtomicBool::new(false),
            activity: Mutex::new(SourceActivity::None),
            prefer_folder_art: AtomicBool::new(false),
            host: OnceLock::new(),
            tag_editing: Arc::new(TagEditing::default()),
            flags: OnceLock::new(),
            health: OnceLock::new(),
            mixes: OnceLock::new(),
            measures: Arc::new(MeasureCache::default()),
            watch: PlaybackWatch::default(),
            analysis: OnceLock::new(),
            fetcher: OnceLock::new(),
        }
    }

    /// Gives the source the looked-up pictures' job (once per process). Until then
    /// [`LocalSource::wake_fetcher`] does nothing.
    pub fn attach_fetcher(&self, fetcher: ArtFetcher) {
        if let Err(extra) = self.fetcher.set(fetcher) {
            extra.stop();
        }
    }

    /// Asks the looked-up pictures' job for a pass: the library opened or changed, a
    /// setting changed, or TIDAL signed in.
    pub fn wake_fetcher(&self) {
        if let Some(fetcher) = self.fetcher.get() {
            fetcher.wake();
        }
    }

    /// The engine's measure source (set once, at the player's build).
    pub fn measure_cache(&self) -> Arc<MeasureCache> {
        Arc::clone(&self.measures)
    }

    /// What the engine's events said about playback.
    pub fn watch(&self) -> &PlaybackWatch {
        &self.watch
    }

    /// Starts the analysis service (once per process). Until then the cache answers
    /// nothing and the status says Local is unavailable.
    pub fn attach_analysis(
        &self,
        host: Arc<dyn AnalysisHost>,
        timing: AnalysisTiming,
    ) -> std::io::Result<()> {
        if self.analysis.get().is_none() {
            let service = AnalysisService::start(host, self.measure_cache(), timing)?;
            if let Err(extra) = self.analysis.set(service) {
                extra.stop(Duration::ZERO);
            }
        }
        Ok(())
    }

    /// The analysis service, once attached.
    pub fn analysis(&self) -> Option<&AnalysisService> {
        self.analysis.get()
    }

    /// One engine event (an engine listener: it runs on the engine's threads, so this only
    /// records it and wakes the analysis threads).
    pub fn playback_event(&self, event: &oxitide_audio::engine::EngineEvent) {
        let change = self.watch.on_event(event, Instant::now());
        let window = change.window && self.measures.want(self.watch.window());
        if window || change.playback {
            if let Some(analysis) = self.analysis.get() {
                analysis.wake();
            }
        }
    }

    /// Starts the local mixes service (once per process). Until then every hook below is
    /// a no-op and `local_mixes` answers nothing.
    pub fn attach_mixes(&self, host: Arc<dyn MixHost>) -> std::io::Result<()> {
        self.attach_mixes_timed(host, MixTiming::default())
    }

    /// [`attach_mixes`](Self::attach_mixes) with its own debounce (tests shorten it).
    pub fn attach_mixes_timed(
        &self,
        host: Arc<dyn MixHost>,
        timing: MixTiming,
    ) -> std::io::Result<()> {
        if self.mixes.get().is_none() {
            let _ = self.mixes.set(MixService::start(host, timing)?);
        }
        Ok(())
    }

    /// The local mixes service, once attached.
    pub fn mixes(&self) -> Option<&MixService> {
        self.mixes.get()
    }

    /// Starts the tag-health service (once per process). Until then every hook below is
    /// a no-op.
    pub fn attach_health(&self, host: Arc<dyn HealthHost>) -> std::io::Result<()> {
        self.attach_health_timed(host, Timing::default())
    }

    /// [`attach_health`](Self::attach_health) with its own debounce (tests shorten it).
    pub fn attach_health_timed(
        &self,
        host: Arc<dyn HealthHost>,
        timing: Timing,
    ) -> std::io::Result<()> {
        if self.health.get().is_none() {
            let _ = self.health.set(TagHealth::start(host, timing)?);
        }
        Ok(())
    }

    /// The tag-health service, once attached.
    pub fn health(&self) -> Option<&TagHealth> {
        self.health.get()
    }

    /// The index changed (a tag job or restore ended, a folder was removed, missing tracks
    /// were forgotten): tag health recomputes once the changes go quiet.
    pub fn index_changed(&self) {
        if let Some(health) = self.health.get() {
            health.note();
        }
        if let Some(mixes) = self.mixes.get() {
            mixes.note_index();
        }
        if let Some(analysis) = self.analysis.get() {
            analysis.note_index();
        }
        self.wake_fetcher();
    }

    /// A scan ended; `changed` when it added, updated or removed a file, or chose a
    /// file's art again.
    pub fn scan_finished(&self, changed: bool) {
        if let Some(health) = self.health.get() {
            health.note_scan(changed);
        }
        if let Some(mixes) = self.mixes.get() {
            mixes.note_scan(changed);
        }
        if let Some(analysis) = self.analysis.get() {
            analysis.note_index();
        }
        // Also after a scan that changed nothing: the first one after startup, and a
        // miss that came due.
        self.wake_fetcher();
    }

    /// Gives the source the content-blocking flag store (once per process). Every
    /// read that returns track rows then notes their explicit flags there, so a
    /// queue filter or a play command answers for a `local:` ref from memory,
    /// with no query per row (V2-D13). Only what the index already says is noted.
    pub fn set_flags(&self, flags: Arc<TrackFlagsStore>) {
        let _ = self.flags.set(flags);
    }

    fn note_explicit<'a>(&self, rows: impl IntoIterator<Item = &'a TrackSummary>) {
        if let Some(flags) = self.flags.get() {
            flags.record_local_explicit(rows.into_iter().map(|row| (&row.track, row.explicit)));
        }
    }

    /// The tag editor's state.
    pub fn tag_editing(&self) -> &Arc<TagEditing> {
        &self.tag_editing
    }

    pub fn lookup(&self) -> Arc<dyn VolumeLookup + Send + Sync> {
        Arc::clone(&self.lookup)
    }

    /// Replaces the library folders in the source and in the catalog. What is
    /// known about a folder that stays is kept. Reads no OS state: a folder's
    /// volume is looked up by [`refresh_presence`](Self::refresh_presence).
    pub fn set_roots(&self, roots: Vec<LibraryRoot>) {
        {
            let mut folders = write(&self.folders);
            let previous = std::mem::take(&mut *folders);
            *folders = roots
                .into_iter()
                .map(|root| {
                    match previous
                        .iter()
                        .find(|folder| root_key(&folder.root) == root_key(&root))
                    {
                        Some(known) => Folder {
                            root,
                            files: known.files,
                            present: known.present,
                            last_kind: known.last_kind,
                            last_label: known.last_label.clone(),
                        },
                        None => Folder {
                            root,
                            files: 0,
                            present: None,
                            last_kind: None,
                            last_label: None,
                        },
                    }
                })
                .collect();
        }
        self.sync_catalog();
    }

    /// Hands the current folders to the catalog, when the library is open.
    fn sync_catalog(&self) {
        if let Ok(library) = self.library() {
            library.catalog.set_roots(self.roots());
        }
    }

    /// Takes a folder out of the source, keeping its place: scans stop covering
    /// it and the catalog stops serving it. [`restore_folder`](Self::restore_folder)
    /// puts it back.
    fn take_folder(&self, id: &str) -> Option<(usize, Folder)> {
        let taken = {
            let mut folders = write(&self.folders);
            let position = folders
                .iter()
                .position(|folder| root_id(&folder.root) == id)?;
            (position, folders.remove(position))
        };
        self.sync_catalog();
        Some(taken)
    }

    /// Puts a folder taken by [`take_folder`](Self::take_folder) back at its
    /// position, unless the same folder is already there.
    fn restore_folder(&self, position: usize, folder: Folder) {
        {
            let mut folders = write(&self.folders);
            if !folders
                .iter()
                .any(|known| root_key(&known.root) == root_key(&folder.root))
            {
                let at = position.min(folders.len());
                folders.insert(at, folder);
            }
        }
        self.sync_catalog();
    }

    /// Starts a folder change: a removal, or an add's config write. One change
    /// runs at a time, so the folders in memory and the config never disagree
    /// between two steps of a change. Dropping the guard ends the change.
    pub fn begin_folder_change(&self) -> Result<FolderChange<'_>, String> {
        if self.changing.swap(true, Ordering::SeqCst) {
            return Err("another library folder change is in progress".to_owned());
        }
        Ok(FolderChange {
            flag: &self.changing,
        })
    }

    /// Removes a library folder in the order a crash cannot strand, since
    /// `local.db` is a rebuildable cache and the config is not (V2-D23):
    ///
    /// 1. The folder leaves the source in memory, keeping its place: its scans
    ///    stop and the catalog stops serving it.
    /// 2. Its rows are forgotten. The host cancels a scan that covers the folder
    ///    first.
    /// 3. `save` writes the config without the folder. The app runs it on the
    ///    main thread, beside the other settings writers.
    ///
    /// The config names the folder until step 3, so a crash in between leaves
    /// the folder configured, and the next start's scan restores its rows. When
    /// step 2 fails, the folder goes back in memory and the config is untouched.
    /// When step 3 fails, the folder goes back in memory and a scan of it is
    /// queued, so its rows come back.
    pub async fn remove_folder<F, Fut>(&self, id: &str, save: F) -> Result<LibraryRoot, String>
    where
        F: FnOnce(LibraryRoot) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        let _change = self.begin_folder_change()?;
        let host = self.require_host()?;
        let (position, folder) = self
            .take_folder(id)
            .ok_or_else(|| format!("no library folder has the id {id}"))?;
        let root = folder.root.clone();
        if let Err(error) = host.forget_root(root.clone()).await {
            self.restore_folder(position, folder);
            return Err(error);
        }
        if let Err(error) = save(root.clone()).await {
            self.restore_folder(position, folder);
            if let Err(scan_error) = self.scan_folder(&root) {
                tracing::warn!(
                    "the restored library folder is scanned at the next start: {scan_error}"
                );
            }
            return Err(error);
        }
        Ok(root)
    }

    /// The configured library folders, in config order.
    pub fn roots(&self) -> Vec<LibraryRoot> {
        read(&self.folders)
            .iter()
            .map(|folder| folder.root.clone())
            .collect()
    }

    /// The folders a scan covers: all of them, or the named ones that still exist.
    pub fn scan_roots(&self, scope: &Scope) -> Vec<LibraryRoot> {
        self.roots()
            .into_iter()
            .filter(|root| match scope {
                Scope::All => true,
                Scope::Roots(keys) => keys.contains(&root_key(root)),
            })
            .collect()
    }

    /// Records the indexed file counts the host read after a scan.
    pub fn set_file_counts(&self, counts: Vec<(RootKey, u64)>) {
        for folder in write(&self.folders).iter_mut() {
            if let Some((_, files)) = counts
                .iter()
                .find(|(key, _)| *key == root_key(&folder.root))
            {
                folder.files = *files;
            }
        }
    }

    /// Records what the OS said about a folder's volume: whether it is mounted
    /// and, when it is, its kind and label. The badge keeps the last kind seen
    /// while the volume is gone.
    pub fn note_volume(&self, root: &LibraryRoot, found: Option<&VolumeInfo>) {
        let mut moved = false;
        for folder in write(&self.folders).iter_mut() {
            if root_key(&folder.root) == root_key(root) {
                moved |= (folder.present == Some(false)) != found.is_none();
                folder.present = Some(found.is_some());
                if let Some(volume) = found {
                    folder.last_kind = Some(volume.kind);
                    folder.last_label = volume.label.clone();
                }
            }
        }
        // With the folders' lock released: the analysis counts what waits for the drive.
        if moved {
            if let Some(analysis) = self.analysis.get() {
                analysis.drives_changed();
            }
        }
    }

    /// The volumes of the folders last seen away. Memory only.
    pub fn away_volumes(&self) -> Vec<VolumeId> {
        let mut away: Vec<VolumeId> = read(&self.folders)
            .iter()
            .filter(|folder| folder.present == Some(false))
            .map(|folder| folder.root.volume.clone())
            .collect();
        away.sort();
        away.dedup();
        away
    }

    /// Asks the OS which folders' volumes are mounted and notes the answers. It
    /// reads volumes only, never a file, but a drive that is asleep can make the
    /// query wait. Call it on the blocking pool or a dedicated thread, never on an
    /// async worker or the main thread, and never under a lock.
    pub fn refresh_presence(&self) {
        for root in self.roots() {
            if let Ok(found) = self.lookup.find(&root.volume) {
                self.note_volume(&root, found.as_ref());
            }
        }
    }

    /// Each folder as the commands report it. Mounted state, kind and label come
    /// from what was last noted. A mounted folder's path is resolved now, which
    /// asks the OS, so call this on the blocking pool, never on an async worker or
    /// the main thread.
    pub fn folder_views(&self) -> Vec<FolderView> {
        let folders = read(&self.folders).clone();
        folders
            .into_iter()
            .map(|folder| {
                let present = folder.present != Some(false);
                FolderView {
                    path: if present {
                        folder.root.resolve(self.lookup.as_ref())
                    } else {
                        None
                    },
                    volume_label: folder
                        .last_label
                        .clone()
                        .or_else(|| folder.root.label.clone()),
                    kind: folder.last_kind,
                    present,
                    files: folder.files,
                    root: folder.root,
                }
            })
            .collect()
    }

    /// The open library, or why reads cannot be answered.
    pub fn library(&self) -> Result<Arc<LocalLibrary>, SourceError> {
        let opening = read(&self.opening);
        if let Some(library) = &opening.library {
            return Ok(Arc::clone(library));
        }
        Err(SourceError::Unavailable(
            opening.error.clone().unwrap_or_else(|| OPENING.to_owned()),
        ))
    }

    /// Attaches the open index and its catalog.
    pub fn attach(&self, library: LocalLibrary, status: OpenStatus) {
        let mut opening = write(&self.opening);
        opening.library = Some(Arc::new(library));
        opening.status = Some(status);
    }

    /// Records that `local.db` could not be opened at all.
    pub fn fail_open(&self, message: String) {
        write(&self.opening).error = Some(message);
    }

    /// Hands the source the open `library.db` for its favorites. The weak handle
    /// does not keep the library open: `AppState` holds the strong one.
    pub fn attach_library(&self, library: Weak<LibraryFile>) {
        *write(&self.favorites) = FavoritesSlot::Attached(library);
    }

    /// Records why `library.db` could not be opened; favorites answer with it.
    pub fn fail_library(&self, message: String) {
        *write(&self.favorites) = FavoritesSlot::Failed(message);
    }

    /// The open `library.db`, or why favorites cannot be answered now.
    fn favorites_library(&self) -> Result<Arc<LibraryFile>, SourceError> {
        match &*read(&self.favorites) {
            FavoritesSlot::Opening => Err(SourceError::Unavailable(LIBRARY_OPENING.to_owned())),
            FavoritesSlot::Attached(library) => library
                .upgrade()
                .ok_or_else(|| SourceError::Unavailable(LIBRARY_CLOSED.to_owned())),
            FavoritesSlot::Failed(message) => Err(SourceError::Unavailable(message.clone())),
        }
    }

    /// Sets or clears one favorite in `library.db`. An album or artist that needs
    /// anchors reads the catalog, which is `Unavailable` while `local.db` is not open.
    async fn set_favorite(&self, item: Item, favorite: bool) -> Result<(), SourceError> {
        let library = self.favorites_library()?;
        favorites::set(library, self.library(), item, favorite).await
    }

    /// What opening `local.db` did, once it is open. The notices show it when the
    /// file was rebuilt.
    pub fn open_status(&self) -> Option<OpenStatus> {
        read(&self.opening).status.clone()
    }

    pub fn host(&self) -> Option<&ScanHost> {
        self.host.get()
    }

    /// Installs the scan host. A host is installed once per process.
    pub fn install_host(&self, host: ScanHost) -> Result<(), ScanHost> {
        self.host.set(host)
    }

    /// The scan host, or why there is none: the library is still opening, or
    /// `local.db` could not be opened. Every command that changes the folders or
    /// the index needs it, so a folder is never saved that cannot be scanned, and
    /// a folder is never removed from the config while its rows stay indexed.
    pub fn require_host(&self) -> Result<&ScanHost, String> {
        let error = read(&self.opening).error.clone();
        if let Some(message) = error {
            return Err(message);
        }
        self.host().ok_or_else(|| OPENING.to_owned())
    }

    /// Queues a scan on the host.
    pub fn request_scan(&self, scope: Scope) -> Result<(), String> {
        self.require_host()?.request(scope)
    }

    /// Queues a scan of every folder.
    pub fn rescan_all(&self) -> Result<(), String> {
        self.request_scan(Scope::All)
    }

    /// Queues a scan of one folder.
    pub fn scan_folder(&self, root: &LibraryRoot) -> Result<(), String> {
        self.request_scan(Scope::Roots(vec![root_key(root)]))
    }

    /// Removes the unavailable locations and the tracks left with none.
    pub async fn forget_missing(&self) -> Result<ForgetReport, String> {
        self.require_host()?.forget_missing().await
    }

    /// Removes the unavailable locations, then the Local favorites whose item is gone
    /// (V2-D31), as one job on the scan thread: no scan runs between the forget and the
    /// decision that reads the index. The folders' file counts follow the same index.
    pub async fn forget_missing_and_dangling(
        &self,
        library: Arc<LibraryFile>,
    ) -> Result<(ForgetReport, Dangling), String> {
        let roots = self.roots();
        let (report, dangling, counts) = self
            .require_host()?
            .exclusive(move |index| {
                let report = index
                    .forget_missing()
                    .map_err(|error| format!("cannot forget the missing tracks: {error}"))?;
                let dangling = favorites::forget_dangling(&library, index)?;
                Ok::<_, String>((report, dangling, root_file_counts(index, &roots)))
            })
            .await??;
        self.set_file_counts(counts);
        self.index_changed();
        Ok((report, dangling))
    }

    /// Whether a library folder's volume was last seen absent. Memory only: the answer
    /// is as fresh as the last `refresh_presence`.
    pub fn any_folder_absent(&self) -> bool {
        read(&self.folders)
            .iter()
            .any(|folder| folder.present == Some(false))
    }

    pub fn prefer_folder_art(&self) -> bool {
        self.prefer_folder_art.load(Ordering::SeqCst)
    }

    pub fn set_prefer_folder_art(&self, prefer: bool) {
        self.prefer_folder_art.store(prefer, Ordering::SeqCst);
    }

    pub fn set_activity(&self, activity: SourceActivity) {
        *lock(&self.activity) = activity;
    }

    /// Stops the analysis and the scan thread (each bounded; see [`ScanHost::shutdown`]).
    pub fn shutdown(&self) {
        if let Some(analysis) = self.analysis.get() {
            // The file in flight stops at its next decoded buffer.
            analysis.stop(ANALYSIS_STOP_WAIT);
        }
        if let Some(host) = self.host() {
            host.shutdown();
        }
    }

    /// Whether Local can be removed now: its index was opened or failed to open. While
    /// the startup open runs, a removal would race it.
    pub fn removal_ready(&self) -> Result<(), String> {
        let opening = read(&self.opening);
        if self.host().is_some() || opening.error.is_some() {
            Ok(())
        } else {
            Err(OPENING.to_owned())
        }
    }

    /// Stops the scan thread and releases `local.db`, the first part of removing Local
    /// (V2-D38). The catalog goes first, once its reads have finished (`catalog_wait`
    /// at most); if a read still holds it, the catalog goes back and nothing is stopped.
    /// Afterwards the source answers that a restart is needed, since this process does
    /// not start the scan thread again. Nothing is deleted here: the caller deletes the
    /// file once this returns. Blocking (a dropped catalog joins its thread): plain thread.
    pub fn stop_and_release(&self, catalog_wait: Duration) -> Result<(), String> {
        // A tag-health pass holds the index while it reads: it ends before `local.db` goes.
        if let Some(health) = self.health.get() {
            if !health.pause(STOP_WAIT) {
                health.resume();
                return Err(
                    "a tag-health check of the local library is still running; try again in a moment"
                        .to_owned(),
                );
            }
        }
        // So does a mixes pass.
        if let Some(mixes) = self.mixes.get() {
            if !mixes.pause(STOP_WAIT) {
                mixes.resume();
                if let Some(health) = self.health.get() {
                    health.resume();
                }
                return Err(
                    "the local mixes are still being made; try again in a moment".to_owned(),
                );
            }
        }
        // And the analysis job and its helper, which hold it for each read and write.
        if let Some(analysis) = self.analysis.get() {
            if !analysis.pause(STOP_WAIT) {
                analysis.resume();
                if let Some(health) = self.health.get() {
                    health.resume();
                }
                if let Some(mixes) = self.mixes.get() {
                    mixes.resume();
                }
                return Err(
                    "the local library is still being analysed; try again in a moment".to_owned(),
                );
            }
        }
        if let Err(error) = self.detach_catalog(catalog_wait) {
            // Nothing was stopped: tag health, the mixes and the analysis go on.
            if let Some(health) = self.health.get() {
                health.resume();
            }
            if let Some(mixes) = self.mixes.get() {
                mixes.resume();
            }
            if let Some(analysis) = self.analysis.get() {
                analysis.resume();
            }
            return Err(error);
        }
        // Local's data goes: AutoMix has no stored measures for it any more.
        if let Some(analysis) = self.analysis.get() {
            analysis.clear();
        } else {
            self.measures.clear();
        }
        // Not the app-exit bound: the thread closes `local.db` as it ends, and the
        // caller deletes the file next.
        let stopped = self
            .host()
            .is_none_or(|host| host.shutdown_within(STOP_WAIT));
        {
            let mut opening = write(&self.opening);
            opening.error = Some(RESTART_FOR_LOCAL.to_owned());
            opening.status = None;
        }
        if stopped {
            Ok(())
        } else {
            Err(
                "the local library's scan is still stopping; restart OxiTide, then remove Local again"
                    .to_owned(),
            )
        }
    }

    /// Takes the catalog out of the source and drops it once no read holds it. Dropping
    /// it joins its reader thread, which is why this runs on a plain thread.
    fn detach_catalog(&self, wait: Duration) -> Result<(), String> {
        let Some(mut shared) = write(&self.opening).library.take() else {
            return Ok(());
        };
        let deadline = Instant::now() + wait;
        loop {
            match Arc::try_unwrap(shared) {
                Ok(library) => {
                    drop(library);
                    return Ok(());
                }
                Err(still_shared) => {
                    if Instant::now() >= deadline {
                        write(&self.opening).library = Some(still_shared);
                        return Err(
                            "a read of the local library is still running; try again in a moment"
                                .to_owned(),
                        );
                    }
                    shared = still_shared;
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
}

/// `local.db` in the data root: the file `open_at_startup` opens.
pub fn database_path() -> Option<PathBuf> {
    config::data_root().map(|root| root.join(DATABASE_FILE_NAME))
}

/// Deletes `local.db` with its `-wal` and `-shm`, once the index is released (V2-D31: a
/// cache, rebuilt by a scan). The sidecars go first, so none can be applied to a new file
/// of the same name. A file still held open fails the removal.
pub fn delete_index_files(database: &Path) -> Result<(), String> {
    for suffix in ["-wal", "-shm", ""] {
        let mut name = database.as_os_str().to_owned();
        name.push(suffix);
        let path = PathBuf::from(name);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot delete {}: {error}", path.display())),
        }
    }
    Ok(())
}

impl Source for LocalSource {
    fn key(&self) -> &SourceKey {
        &self.key
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn name(&self) -> String {
        LOCAL_NAME.to_owned()
    }

    /// `error` when `local.db` could not be opened; `needs_setup` with no folder;
    /// `unavailable` when every folder's volume was last seen absent; else
    /// `ready`. Memory only: the registry calls this under its lock.
    fn status(&self) -> SourceStatus {
        let error = read(&self.opening).error.clone();
        if let Some(message) = error {
            return SourceStatus {
                state: SourceState::Error,
                message: Some(message),
            };
        }
        let folders = read(&self.folders);
        if folders.is_empty() {
            return SourceStatus {
                state: SourceState::NeedsSetup,
                message: None,
            };
        }
        if folders.iter().all(|folder| folder.present == Some(false)) {
            SourceStatus {
                state: SourceState::Unavailable,
                message: Some(NO_DRIVE.to_owned()),
            }
        } else {
            SourceStatus {
                state: SourceState::Ready,
                message: None,
            }
        }
    }

    fn activity(&self) -> SourceActivity {
        *lock(&self.activity)
    }

    fn playback(&self) -> &dyn Playback {
        self
    }

    fn metadata(&self) -> &dyn Metadata {
        self
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn as_library(&self) -> Option<&dyn Library> {
        Some(self)
    }

    fn as_favorites(&self) -> Option<&dyn Favorites> {
        Some(self)
    }
}

impl Playback for LocalSource {
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError> {
        let library = self.library()?;
        Playback::resolve(&library.catalog, track, quality)
    }
}

#[async_trait]
impl Metadata for LocalSource {
    async fn track_summaries(
        &self,
        tracks: &[TrackRef],
    ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
        let library = self.library()?;
        let summaries = Metadata::track_summaries(&library.catalog, tracks).await?;
        self.note_explicit(summaries.iter().flatten());
        Ok(summaries)
    }
}

#[async_trait]
impl Library for LocalSource {
    async fn albums(&self, query: &AlbumQuery) -> Result<Paged<AlbumSummary>, SourceError> {
        let library = self.library()?;
        Library::albums(&library.catalog, query).await
    }

    async fn artists(&self, query: &ArtistQuery) -> Result<Paged<ArtistSummary>, SourceError> {
        let library = self.library()?;
        Library::artists(&library.catalog, query).await
    }

    async fn tracks(
        &self,
        query: &oxitide_core::TrackQuery,
    ) -> Result<Paged<TrackSummary>, SourceError> {
        let library = self.library()?;
        let page = Library::tracks(&library.catalog, query).await?;
        self.note_explicit(&page.items);
        Ok(page)
    }

    async fn album(&self, album: &AlbumRef) -> Result<AlbumDetail, SourceError> {
        let library = self.library()?;
        let detail = Library::album(&library.catalog, album).await?;
        self.note_explicit(&detail.tracks);
        Ok(detail)
    }

    async fn artist(&self, artist: &ArtistRef) -> Result<ArtistDetail, SourceError> {
        let library = self.library()?;
        Library::artist(&library.catalog, artist).await
    }

    async fn genres(&self, within: &[String]) -> Result<Vec<GenreHit>, SourceError> {
        let library = self.library()?;
        Library::genres(&library.catalog, within).await
    }

    async fn folder(
        &self,
        id: Option<&str>,
        page: Page,
    ) -> Result<Paged<FolderEntry>, SourceError> {
        let library = self.library()?;
        let listing = Library::folder(&library.catalog, id, page).await?;
        self.note_explicit(listing.items.iter().filter_map(|entry| match entry {
            FolderEntry::Track(track) => Some(track),
            FolderEntry::Folder { .. } => None,
        }));
        Ok(listing)
    }
}

#[async_trait]
impl Search for LocalSource {
    async fn search(&self, query: &str, limit: u32) -> Result<SearchHits, SourceError> {
        let library = self.library()?;
        let hits = Search::search(&library.catalog, query, limit).await?;
        self.note_explicit(&hits.tracks);
        Ok(hits)
    }
}

#[async_trait]
impl Favorites for LocalSource {
    /// The whole set, with stale albums and artists re-found (V2-D12). Re-find
    /// runs only while the index is idle: during a scan an album can be briefly
    /// absent, and a move is permanent, so the rows are answered as stored instead.
    async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError> {
        let library = self.favorites_library()?;
        let catalog = match self.activity() {
            SourceActivity::None => self.library().ok(),
            _ => None,
        };
        favorites::read_set(library, catalog).await
    }

    async fn set_track(&self, track: &TrackRef, favorite: bool) -> Result<(), SourceError> {
        self.set_favorite(Item::Track(track.clone()), favorite)
            .await
    }

    async fn set_album(&self, album: &AlbumRef, favorite: bool) -> Result<(), SourceError> {
        self.set_favorite(Item::Album(album.clone()), favorite)
            .await
    }

    async fn set_artist(&self, artist: &ArtistRef, favorite: bool) -> Result<(), SourceError> {
        self.set_favorite(Item::Artist(artist.clone()), favorite)
            .await
    }
}

/// Opens `local.db` at `path`, attaches its catalog and starts the scan host
/// with the first scan of every folder. Blocking and disk-bound: it runs on the
/// startup background thread, never on the S1 path (V2-D23).
pub fn open_library(
    source: &Arc<LocalSource>,
    path: &Path,
    runner: Arc<dyn ScanRunner>,
    announce: Arc<dyn Fn() + Send + Sync>,
    lower_priority: bool,
) {
    let opened = match Index::open(path) {
        Ok(opened) => opened,
        Err(error) => {
            tracing::error!("the local library could not be opened: {error}");
            source.fail_open(format!("the local library could not be opened: {error}"));
            announce();
            return;
        }
    };
    log_open(&opened.status);
    let index = Arc::new(opened.index);
    let catalog = match LocalCatalog::new(Arc::clone(&index), source.lookup(), source.roots()) {
        Ok(catalog) => catalog,
        Err(error) => {
            source.fail_open(format!(
                "the local library's reader could not start: {error}"
            ));
            announce();
            return;
        }
    };
    source.attach(LocalLibrary { catalog }, opened.status);
    let host = ScanHost::start(HostConfig {
        source: Arc::downgrade(source),
        index,
        lookup: source.lookup(),
        runner,
        announce: Arc::clone(&announce),
        poll_interval: POLL_INTERVAL,
        lower_priority,
    });
    match host {
        Ok(host) => {
            if source.install_host(host).is_err() {
                tracing::warn!("the local scan host was already running");
            }
            if let Err(error) = source.request_scan(Scope::All) {
                tracing::warn!("the first local scan did not start: {error}");
            }
        }
        Err(error) => {
            tracing::error!("the local scan thread could not start: {error}");
            source.fail_open(format!("the local scan thread could not start: {error}"));
        }
    }
    announce();
}

fn log_open(status: &OpenStatus) {
    match status {
        OpenStatus::Ready => tracing::info!("local.db opened"),
        OpenStatus::RebuiltNewer {
            found,
            supported,
            renamed_to,
        } => tracing::warn!(
            found,
            supported,
            renamed_to = %renamed_to.display(),
            "local.db was written by a newer build; it was moved aside and a scan rebuilds it"
        ),
        OpenStatus::RebuiltCorrupt { reason, renamed_to } => tracing::warn!(
            %reason,
            renamed_to = %renamed_to.display(),
            "local.db was damaged; it was moved aside and a scan rebuilds it"
        ),
    }
}

/// Startup wiring: `local.db` in the data root and the scan host. The folders
/// come from the config through `main`, which sets them before the window opens,
/// so this never overwrites a folder change. Called from the startup background
/// thread.
pub fn open_at_startup(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(source) = state.sources.local() else {
        return;
    };
    let notify = announcer(app);
    // Before the first scan, so the first scan's end is noted (V2-D40).
    if let Err(error) = source.attach_health(Arc::new(LocalHealthHost {
        source: Arc::downgrade(&source),
        app: app.clone(),
    })) {
        tracing::warn!("the tag-health thread could not start: {error}");
    }
    // Likewise the local mixes (V2-D15), and the history tells them about a finished play.
    if let Err(error) = source.attach_mixes(Arc::new(LocalMixHost {
        source: Arc::downgrade(&source),
        app: app.clone(),
    })) {
        tracing::warn!("the local mixes thread could not start: {error}");
    }
    // The background analysis (V2-D28): it waits until the index below is open.
    if let Err(error) = source.attach_analysis(
        Arc::new(LocalAnalysisHost::new(Arc::downgrade(&source), app.clone())),
        AnalysisTiming::default(),
    ) {
        tracing::warn!("the local analysis threads could not start: {error}");
    }
    if let Some(history) = state.history() {
        let observed = Arc::downgrade(&source);
        history.set_observer(move || {
            if let Some(source) = observed.upgrade() {
                if let Some(service) = source.mixes() {
                    service.note_plays();
                }
            }
        });
    }
    let Some(root) = config::data_root() else {
        source.fail_open("no data folder is available for local.db".to_owned());
        notify();
        return;
    };
    // The looked-up pictures (V2-D44): woken below, once the index is open.
    source.attach_fetcher(ArtFetcher::start(
        Arc::new(LocalFetchHost {
            source: Arc::downgrade(&source),
            app: app.clone(),
        }),
        Arc::new(MusicBrainzCovers::new(crate::fetched_art::http_client())),
        crate::fetched_art::store::in_data_root(&root),
    ));
    if let Err(error) = std::fs::create_dir_all(&root) {
        source.fail_open(format!(
            "cannot create the data folder {}: {error}",
            root.display()
        ));
        notify();
        return;
    }
    open_library(
        &source,
        &root.join(DATABASE_FILE_NAME),
        Arc::new(FilesystemScan),
        notify,
        true,
    );
}

/// What the tag-health service reads and reports through the app (V2-D40).
pub struct LocalHealthHost {
    pub source: Weak<LocalSource>,
    pub app: AppHandle,
}

impl HealthHost for LocalHealthHost {
    /// The pass over the open index. The index is upgraded for this call only and dropped
    /// before it returns, so removing Local can delete `local.db`.
    fn check(&self) -> Result<Option<oxitide_local::health::Report>, String> {
        let Some(source) = self.source.upgrade() else {
            return Ok(None);
        };
        let Some(index) = source.host().and_then(|host| host.index()) else {
            return Ok(None);
        };
        let options = oxitide_local::health::Options {
            prefer_folder_art: source.prefer_folder_art(),
        };
        oxitide_local::health::check(&index, options)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn ignores(&self) -> Vec<crate::library::tag_health::Ignore> {
        self.app
            .state::<AppState>()
            .library()
            .ok()
            .and_then(|library| crate::library::tag_health::list_blocking(&library).ok())
            .unwrap_or_default()
    }

    fn changed(&self, count: u32) {
        use tauri::Emitter;
        let _ = self.app.emit(
            super::tag_health::TAG_HEALTH_CHANGED_EVENT,
            super::tag_health::TagHealthChangedDto { count },
        );
    }
}

/// The Local library views reload on this event: the looked-up pictures job found or
/// forgot pictures (V2-D44). No payload.
pub const LOCAL_ART_CHANGED_EVENT: &str = "local_art_changed";

/// What the looked-up pictures job reads and reports through the app (V2-D44).
pub struct LocalFetchHost {
    pub source: Weak<LocalSource>,
    pub app: AppHandle,
}

impl FetchHost for LocalFetchHost {
    fn settings(&self) -> FetchSettings {
        let config = self.app.state::<AppState>().config();
        FetchSettings {
            artist_pictures: config.local.fetch_artist_pictures,
            missing_covers: config.local.fetch_missing_covers,
        }
    }

    /// The open index, upgraded for one call, so removing Local can delete `local.db`.
    fn index(&self) -> Option<Arc<Index>> {
        self.source.upgrade()?.host()?.index()
    }

    fn pictures(&self) -> Option<Arc<dyn PictureLookup>> {
        let client = self.app.state::<AppState>().client.read().ok()?.clone()?;
        Some(Arc::new(TidalPictures::new(client)))
    }

    fn changed(&self) {
        use tauri::Emitter;
        let _ = self.app.emit(LOCAL_ART_CHANGED_EVENT, ());
    }
}

/// What the local mixes service reads and reports through the app (V2-D15).
pub struct LocalMixHost {
    pub source: Weak<LocalSource>,
    pub app: AppHandle,
}

impl MixHost for LocalMixHost {
    /// The rows of the open index. The index is upgraded for this call only and dropped
    /// before it returns, so removing Local can delete `local.db`.
    fn library(&self) -> Result<Option<Vec<oxitide_local::mixes::MixTrack>>, String> {
        let Some(source) = self.source.upgrade() else {
            return Ok(None);
        };
        let Some(index) = source.host().and_then(|host| host.index()) else {
            return Ok(None);
        };
        oxitide_local::mixes::read(&index)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    /// The parsed analyses of the open index, held as `library` holds the index.
    fn analyses(&self) -> Result<Option<crate::mixes::Analyses>, String> {
        let Some(source) = self.source.upgrade() else {
            return Ok(None);
        };
        let Some(index) = source.host().and_then(|host| host.index()) else {
            return Ok(None);
        };
        crate::mixes::features::read(&index).map(Some)
    }

    fn analysed_count(&self) -> Option<u64> {
        let source = self.source.upgrade()?;
        let index = source.host().and_then(|host| host.index())?;
        oxitide_local::analysis::counts(&index, oxitide_audio::analysis::ANALYSIS_VERSION)
            .ok()
            .map(|counts| counts.analysed)
    }

    fn is_analysed(&self, track: &str) -> bool {
        let Some(source) = self.source.upgrade() else {
            return false;
        };
        let Some(index) = source.host().and_then(|host| host.index()) else {
            return false;
        };
        oxitide_local::analysis::stored(
            &index,
            oxitide_audio::analysis::ANALYSIS_VERSION,
            &[track.to_owned()],
        )
        .is_ok_and(|rows| !rows.is_empty())
    }

    fn analysis_on(&self) -> bool {
        self.app.state::<AppState>().config().local.analysis
    }

    fn utc_offset(&self, now: i64) -> i64 {
        crate::mixes::local_utc_offset(now)
    }

    fn day_start_hour(&self) -> u32 {
        self.app
            .state::<AppState>()
            .config()
            .local
            .mixes_day_start_hour
    }

    fn plays(&self) -> Vec<crate::mixes::rules::Play> {
        self.app
            .state::<AppState>()
            .history()
            .map(|history| {
                history
                    .local_plays()
                    .into_iter()
                    .map(|play| crate::mixes::rules::Play {
                        track: play.track,
                        at: play.at,
                        completed: play.completed,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn other_plays(&self) -> Vec<crate::mixes::rules::OtherPlay> {
        self.app
            .state::<AppState>()
            .history()
            .map(|history| history.other_plays())
            .unwrap_or_default()
    }

    fn now(&self) -> i64 {
        crate::mixes::unix_now()
    }

    fn changed(&self) {
        use tauri::Emitter;
        let _ = self.app.emit(crate::mixes::LOCAL_MIXES_CHANGED_EVENT, ());
    }
}

/// The announcement the scan host makes: the Local source's current info, emitted
/// as `source_changed`. It reads the state when it runs, so a held announcement
/// carries the latest values.
pub fn announcer(app: &AppHandle) -> Arc<dyn Fn() + Send + Sync> {
    let app = app.clone();
    Arc::new(move || announce(&app.state::<AppState>()))
}

/// Emits the Local source's current info as `source_changed`.
pub fn announce(state: &AppState) {
    if let Some(info) = state.sources.info(LOCAL_SOURCE_KEY) {
        state.sources_changed([info]);
    }
}

/// The native folder dialog (V2-D37). The app shows it through the dialog
/// plugin, called from Rust; tests answer with a fixed choice.
pub trait FolderPicker: Send + Sync {
    /// The folder the user chose, or `None` when the dialog was cancelled.
    fn pick_folder(&self) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + '_>>;
}

/// The picker the app shows.
pub struct NativeFolderPicker(pub AppHandle);

impl FolderPicker for NativeFolderPicker {
    fn pick_folder(&self) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + '_>> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        let mut dialog = self.0.dialog().file();
        if let Some(window) = self.0.get_webview_window("main") {
            dialog = dialog.set_parent(&window);
        }
        dialog.pick_folder(move |choice| {
            let _ = reply.send(choice.and_then(|path| path.into_path().ok()));
        });
        Box::pin(async move { answer.await.ok().flatten() })
    }
}

/// The native image dialog of the tag editor's cover panel (JPEG and PNG), shown
/// through the dialog plugin from Rust: the webview never names a path.
pub struct NativeImagePicker(pub AppHandle);

impl ImagePicker for NativeImagePicker {
    fn pick_image(&self) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + '_>> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        let mut dialog = self
            .0
            .dialog()
            .file()
            .add_filter("JPEG / PNG", &["jpg", "jpeg", "png"]);
        if let Some(window) = self.0.get_webview_window("main") {
            dialog = dialog.set_parent(&window);
        }
        dialog.pick_file(move |choice| {
            let _ = reply.send(choice.and_then(|path| path.into_path().ok()));
        });
        Box::pin(async move { answer.await.ok().flatten() })
    }
}

/// The file of a local track, as `local_track_file` reports it (V2-D18, V2-D41). The
/// path is the primary copy's, and only while its drive is connected. The size, format,
/// duration and copies come from the index, so they still show while the drive is away.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalTrackFileDto {
    /// The primary copy's absolute path; null while its drive is not connected.
    pub path: Option<String>,
    /// Whether the drive that holds the primary copy is connected now.
    pub connected: bool,
    /// The drive's label now, else the label last seen (or the one stored with the folder).
    pub volume_label: Option<String>,
    /// The drive's kind for the USB / This PC badge: the kind last seen while it is away.
    pub badge: LocalBadge,
    /// The primary copy's size in bytes, as indexed.
    pub size_bytes: u64,
    /// The file's codec, sample rate, bit depth, channels and bitrate (core's `AudioFormat`).
    pub format: AudioFormat,
    /// The track's duration in whole seconds.
    pub duration_secs: u64,
    /// The copies the index last found available; an unavailable primary is not counted.
    pub copies: u64,
}

/// Why "Show in folder" refuses: the primary copy's drive is away.
const FILE_DRIVE_AWAY: &str = "the drive that holds this file is not connected";
/// Why "Show in folder" refuses: the drive is connected, but the file is not on it.
const FILE_GONE: &str = "the file is no longer on its drive";
/// Why "Show in folder" refuses: the library's stored location cannot name a file.
const FILE_NOT_USABLE: &str = "the library's record of this file's location is not usable";

/// Reveals a file in the file manager (V2-D41). The app opens it through the opener
/// plugin, called from Rust; tests record the path instead, so no test opens Explorer.
pub trait FileReveal: Send + Sync {
    fn reveal(&self, path: &Path) -> Result<(), String>;
}

/// The reveal the app shows.
pub struct NativeReveal(pub AppHandle);

impl FileReveal for NativeReveal {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt;
        self.0
            .opener()
            .reveal_item_in_dir(path)
            .map_err(|error| error.to_string())
    }
}

/// The track and its copies from `local.db`, read on the catalog's reader thread (never
/// a runtime worker). A ref of another source, and a track the index does not know, are
/// each named in the refusal.
async fn read_track(
    source: &LocalSource,
    track: &TrackRef,
) -> Result<(Arc<LocalLibrary>, LocalTrack), String> {
    if track.source() != LOCAL_SOURCE_KEY {
        return Err(format!("{track} is not a local track"));
    }
    let library = source.library().map_err(|error| error.to_string())?;
    let found = library
        .catalog
        .track_copies(track)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("{track} is not in the local library"))?;
    Ok((library, found))
}

/// The copy the commands work on: the primary one, else the first the index lists.
fn primary_copy(found: &LocalTrack) -> Result<&LocalLocation, String> {
    found
        .locations
        .iter()
        .find(|location| location.primary)
        .or_else(|| found.locations.first())
        .ok_or_else(|| format!("{} has no copy in the local library", found.track))
}

/// Whether the drive that holds `copy` is connected now, and the copy's path on it when
/// it is. The volume is asked afresh and the answer is noted, as `refresh_presence` does;
/// the path comes from the catalog's own rule. Asks the OS: blocking pool only.
fn drive_state(
    source: &LocalSource,
    catalog: &LocalCatalog,
    copy: &LocalLocation,
) -> (bool, Option<PathBuf>) {
    let mounted = match source.lookup().find(&copy.root.volume) {
        Ok(found) => {
            source.note_volume(&copy.root, found.as_ref());
            found
        }
        // A failed query says nothing about the drive, so nothing is noted.
        Err(_) => None,
    };
    let connected = mounted.is_some();
    let path = if connected {
        catalog.location_path(copy)
    } else {
        None
    };
    (connected, path)
}

/// The configured folder `root` names, as `folder_views` reports it. Folders are matched
/// by their key, not by `==`, as the rest of the source matches them.
fn view_of(source: &LocalSource, root: &LibraryRoot) -> Option<FolderView> {
    source
        .folder_views()
        .into_iter()
        .find(|view| root_key(&view.root) == root_key(root))
}

/// The answer to `local_track_file`, from the index and the drive's state. Blocking.
fn describe(
    source: &LocalSource,
    catalog: &LocalCatalog,
    found: &LocalTrack,
) -> Result<LocalTrackFileDto, String> {
    let copy = primary_copy(found)?;
    let (connected, path) = drive_state(source, catalog, copy);
    let view = view_of(source, &copy.root);
    Ok(LocalTrackFileDto {
        path: path.map(|path| path.display().to_string()),
        connected,
        volume_label: view.as_ref().and_then(|view| view.volume_label.clone()),
        badge: LocalBadge::of(view.as_ref().and_then(|view| view.kind)),
        size_bytes: copy.size,
        format: found.format.clone(),
        duration_secs: found.duration.as_secs(),
        copies: u64::try_from(
            found
                .locations
                .iter()
                .filter(|location| location.available)
                .count(),
        )
        .unwrap_or(u64::MAX),
    })
}

/// `local_track_file`: the file of a local track (V2-D41). The index is read on the
/// catalog's reader thread, and the drive is asked on the blocking pool.
pub async fn track_file(
    source: Arc<LocalSource>,
    track: TrackRef,
) -> Result<LocalTrackFileDto, String> {
    let (library, found) = read_track(&source, &track).await?;
    blocking(move || describe(&source, &library.catalog, &found)).await?
}

/// Where a local track's own files are, for its lyrics (V2-D13): the primary copy's
/// path while its drive is connected, whether the file may hold embedded lyrics, and
/// the copy's state in the index. A track the index does not know, or a library that
/// is not open, gives the empty answer (no file), and the lyrics lookup then goes by
/// name only. The index is read on the reader thread and the drive asked on the
/// blocking pool; no file is touched here.
pub async fn lyrics_file(source: Arc<LocalSource>, track: TrackRef) -> LocalLyricsFile {
    let Ok((library, found)) = read_track(&source, &track).await else {
        return LocalLyricsFile::default();
    };
    blocking(move || {
        let Ok(copy) = primary_copy(&found) else {
            return LocalLyricsFile::default();
        };
        let (_, path) = drive_state(&source, &library.catalog, copy);
        // The index flag does not see an MP3's synchronised lyrics frame, so an MP3
        // is always opened; every other format is opened only when the flag says so.
        let is_mp3 = Path::new(&copy.relative_path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"));
        LocalLyricsFile {
            path,
            may_embed: copy.has_lyrics || is_mp3,
            copy_stamp: copy_stamp(copy.size, copy.mtime),
        }
    })
    .await
    .unwrap_or_default()
}

/// A copy's size and modification time as one number, fixed across runs and Rust
/// versions (it is written to `lyrics.json`).
fn copy_stamp(size: u64, mtime: i64) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in size.to_le_bytes().into_iter().chain(mtime.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// `local_show_in_folder`: reveals a local track's primary copy in the file manager
/// (V2-D41). A drive that is not connected and a file that is no longer on it are refused
/// by name, each with its own message, and nothing is revealed.
pub async fn show_in_folder(
    source: Arc<LocalSource>,
    track: TrackRef,
    reveal: Arc<dyn FileReveal>,
) -> Result<(), String> {
    let (library, found) = read_track(&source, &track).await?;
    blocking(move || {
        let copy = primary_copy(&found)?;
        let (connected, path) = drive_state(&source, &library.catalog, copy);
        if !connected {
            return Err(FILE_DRIVE_AWAY.to_owned());
        }
        let path = path.ok_or_else(|| FILE_NOT_USABLE.to_owned())?;
        if !path.is_file() {
            return Err(FILE_GONE.to_owned());
        }
        reveal.reveal(&path)
    })
    .await?
}

/// Runs `work` on Tauri's blocking pool and waits for its answer. Volume queries
/// can wait on a sleeping drive, so the code that asks the OS runs here: never on
/// an async worker, and never on the main thread.
pub async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())
}

/// The folder the user picks to add (V2-D7), checked against the folders already
/// configured. The dialog is the only await: the volume identity and the clash
/// check ask the OS about volumes, so they run on the blocking pool. A network
/// folder is refused by name. `None` when the dialog was cancelled.
pub async fn pick_root(
    picker: &dyn FolderPicker,
    lookup: Arc<dyn VolumeLookup + Send + Sync>,
    existing: Vec<LibraryRoot>,
) -> Result<Option<LibraryRoot>, String> {
    let Some(path) = picker.pick_folder().await else {
        return Ok(None);
    };
    blocking(move || {
        let root = root_for(&path, lookup.as_ref())?;
        check_new_root(&existing, &root, lookup.as_ref())?;
        Ok(Some(root))
    })
    .await?
}

/// The volume identity of `path` as a library folder.
pub fn root_for(path: &Path, lookup: &dyn VolumeLookup) -> Result<LibraryRoot, String> {
    LibraryRoot::from_path_with(path, lookup).map_err(|error| match error {
        VolumeError::Network(_) => format!(
            "{} is on a network share; a library folder must be on a local drive",
            path.display()
        ),
        other => format!(
            "cannot identify the drive that holds {}: {other}",
            path.display()
        ),
    })
}

/// How a new folder clashes with a configured one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash {
    /// The same folder.
    Same,
    /// The new folder is inside the existing one.
    Inside,
    /// The new folder contains the existing one.
    Around,
}

/// Refuses a folder that is already covered by a configured one, or that covers
/// one (V2-D7): a folder is either its own library root or outside every other.
/// Naming a folder by where it is mounted asks the OS, so this runs on the
/// blocking pool. The main thread uses [`refuse_clash`] instead.
pub fn check_new_root(
    existing: &[LibraryRoot],
    new: &LibraryRoot,
    lookup: &dyn VolumeLookup,
) -> Result<(), String> {
    into_result(clash_message(existing, new, &|root| {
        describe_root(root, lookup)
    }))
}

/// The refusal [`check_new_root`] gives, for the main thread, where the config is
/// written. The folders are named from what is stored, so no OS query runs there.
pub fn refuse_clash(existing: &[LibraryRoot], new: &LibraryRoot) -> Result<(), String> {
    into_result(clash_message(existing, new, &stored_name))
}

fn into_result(message: Option<String>) -> Result<(), String> {
    match message {
        Some(message) => Err(message),
        None => Ok(()),
    }
}

/// The refusal for `new` against the first configured folder it clashes with.
/// `name` says how a folder is called.
fn clash_message(
    existing: &[LibraryRoot],
    new: &LibraryRoot,
    name: &dyn Fn(&LibraryRoot) -> String,
) -> Option<String> {
    existing.iter().find_map(|root| {
        let clash = clash(root, new)?;
        let folder = name(new);
        let stored = name(root);
        Some(match clash {
            Clash::Same => format!("{folder} is already a library folder"),
            Clash::Inside => format!("{folder} is inside the library folder {stored}"),
            Clash::Around => format!("{folder} contains the library folder {stored}"),
        })
    })
}

/// How `new` relates to `existing` on the same volume, or `None` when they do
/// not overlap. Windows folders compare ignoring ASCII case, as NTFS does.
pub fn clash(existing: &LibraryRoot, new: &LibraryRoot) -> Option<Clash> {
    if existing.volume != new.volume {
        return None;
    }
    let a = components(&existing.path_in_volume);
    let b = components(&new.path_in_volume);
    if same_components(&a, &b) {
        Some(Clash::Same)
    } else if starts_with(&b, &a) {
        Some(Clash::Inside)
    } else if starts_with(&a, &b) {
        Some(Clash::Around)
    } else {
        None
    }
}

fn components(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

fn same_components(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && starts_with(a, b)
}

/// Whether `path` starts with `prefix`, component by component.
fn starts_with(path: &[&str], prefix: &[&str]) -> bool {
    path.len() >= prefix.len()
        && path
            .iter()
            .zip(prefix)
            .all(|(part, other)| part_eq(part, other))
}

#[cfg(windows)]
fn part_eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[cfg(not(windows))]
fn part_eq(a: &str, b: &str) -> bool {
    a == b
}

/// A folder as a user reads it: its path while its volume is mounted, else what
/// is stored. Asks the OS, so it runs on the blocking pool.
fn describe_root(root: &LibraryRoot, lookup: &dyn VolumeLookup) -> String {
    match root.resolve(lookup) {
        Some(path) => format!("\"{}\"", path.display()),
        None => stored_name(root),
    }
}

/// A folder as its stored path reads, which is all the main thread can name.
fn stored_name(root: &LibraryRoot) -> String {
    if root.path_in_volume.is_empty() {
        "the root of a drive".to_owned()
    } else {
        format!("\"{}\"", root.path_in_volume)
    }
}

/// The stable id `local_roots` reports and `local_remove_root` takes: the volume
/// identity and the path inside it, as a JSON pair.
pub fn root_id(root: &LibraryRoot) -> String {
    serde_json::to_string(&(root.volume.as_str(), root.path_in_volume.as_str())).unwrap_or_default()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fakes shared by the Local tests: a volume table the test changes between
/// calls, a folder picker with a fixed answer, and library folders built from
/// plain strings. Nothing here touches the OS, a real folder or the app's data.
#[cfg(test)]
pub(crate) mod testing {
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::Mutex;

    use oxitide_local::volume::{
        DriveClass, VolumeError, VolumeId, VolumeInfo, VolumeKind, VolumeLocation, VolumeLookup,
    };

    use super::{FolderPicker, LibraryRoot};

    pub const USB: &str = "win-guid:Volume{00000000-0000-0000-0000-00000000000a}";
    pub const DISK: &str = "win-guid:Volume{00000000-0000-0000-0000-00000000000b}";

    /// Mounted volumes. A path starting with `//` is a network share.
    #[derive(Default)]
    pub struct FakeLookup {
        volumes: Mutex<Vec<VolumeInfo>>,
        /// Drive classes that differ from what the volume's kind gives.
        classes: Mutex<Vec<(VolumeId, DriveClass)>>,
        /// `drive_class` calls so far.
        pub class_queries: std::sync::atomic::AtomicUsize,
    }

    impl FakeLookup {
        pub fn with(volumes: Vec<VolumeInfo>) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                volumes: Mutex::new(volumes),
                ..Self::default()
            })
        }

        /// Answers `class` for the volume `id` (an external disk, which no kind gives).
        pub fn set_class(&self, id: &str, class: DriveClass) {
            let id = VolumeId::from_stored(id);
            let mut classes = self.classes.lock().unwrap();
            classes.retain(|(known, _)| *known != id);
            classes.push((id, class));
        }

        pub fn attach(&self, volume: VolumeInfo) {
            self.volumes.lock().unwrap().push(volume);
        }

        pub fn detach(&self, id: &str) {
            self.volumes
                .lock()
                .unwrap()
                .retain(|volume| volume.id.as_ref().map(VolumeId::as_str) != Some(id));
        }
    }

    impl VolumeLookup for FakeLookup {
        fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
            Ok(self.volumes.lock().unwrap().clone())
        }

        fn drive_class(&self, id: &VolumeId) -> DriveClass {
            self.class_queries
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let set = self
                .classes
                .lock()
                .unwrap()
                .iter()
                .find(|(known, _)| known == id)
                .map(|(_, class)| *class);
            match (set, self.find(id)) {
                (_, Ok(None) | Err(_)) => DriveClass::Unknown,
                (Some(class), Ok(Some(_))) => class,
                (None, Ok(Some(volume))) => volume.kind.into(),
            }
        }

        fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
            let text = path.to_string_lossy().replace('\\', "/");
            if text.starts_with("//") {
                return Err(VolumeError::Network(path.display().to_string()));
            }
            let best = self
                .volumes
                .lock()
                .unwrap()
                .iter()
                .filter_map(|volume| {
                    let mount = volume.mount_point.to_string_lossy().replace('\\', "/");
                    let mount = mount.trim_end_matches('/');
                    let rest = text.strip_prefix(mount)?;
                    if !rest.is_empty() && !rest.starts_with('/') {
                        return None;
                    }
                    Some((
                        mount.len(),
                        volume.clone(),
                        rest.trim_matches('/').to_owned(),
                    ))
                })
                .max_by_key(|(len, _, _)| *len);
            match best {
                Some((_, volume, path_in_volume)) => Ok(VolumeLocation {
                    volume,
                    path_in_volume,
                }),
                None => Err(VolumeError::NoVolume(path.display().to_string())),
            }
        }
    }

    pub fn drive(id: &str, mount: &str, kind: VolumeKind) -> VolumeInfo {
        VolumeInfo {
            id: Some(VolumeId::from_stored(id)),
            mount_point: PathBuf::from(mount),
            label: Some("SOLO".to_owned()),
            kind,
        }
    }

    pub fn folder(volume: &str, path: &str) -> LibraryRoot {
        LibraryRoot {
            volume: VolumeId::from_stored(volume),
            path_in_volume: path.to_owned(),
            label: Some("SOLO".to_owned()),
        }
    }

    /// A picker that answers with a fixed choice.
    pub struct FixedPicker(pub Option<PathBuf>);

    impl FolderPicker for FixedPicker {
        fn pick_folder(&self) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + '_>> {
            Box::pin(std::future::ready(self.0.clone()))
        }
    }

    /// A fresh temp folder for a test's `local.db`; the app's data root is never used.
    /// A scan that finds nothing to scan: for tests that only need the index open.
    struct NothingToScan;

    impl super::super::scan_host::ScanRunner for NothingToScan {
        fn scan(
            &self,
            _index: &oxitide_local::index::Index,
            _roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &oxitide_local::scan::ScanOptions,
            _observer: &mut dyn oxitide_local::scan::ScanObserver,
        ) -> oxitide_local::scan::ScanReport {
            oxitide_local::scan::ScanReport::default()
        }
    }

    /// Opens `local.db` at `database` for `source` and starts its scan host, as the
    /// startup does, with a scan that does nothing.
    pub fn open_without_scanning(source: &std::sync::Arc<super::LocalSource>, database: &Path) {
        let announce: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        super::open_library(
            source,
            database,
            std::sync::Arc::new(NothingToScan),
            announce,
            false,
        );
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = crate::test_dirs::scratch_path(&format!("local-app-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    use oxitide_core::ReplayGain;
    use oxitide_local::audio_key::AudioKey;
    use oxitide_local::index::{KeyedLocation, LocationKey, NewLocation, OpenStatus};
    use oxitide_local::scan::{ScanObserver, ScanOptions, ScanReport};
    use oxitide_local::tags::FileTags;
    use oxitide_local::volume::{VolumeError, VolumeInfo, VolumeKind, VolumeLocation};

    use super::testing::{
        drive, folder, open_without_scanning, temp_dir, FakeLookup, FixedPicker, DISK, USB,
    };
    use super::*;
    use crate::library::favorites::testing::{at, Fixture, Meta};
    use crate::library::open;
    use crate::library::testing::{day, Scratch};

    /// A scan runner that reports the roots it was given and does nothing else.
    struct RecordingScan {
        runs: Mutex<mpsc::Sender<Vec<LibraryRoot>>>,
    }

    impl ScanRunner for RecordingScan {
        fn scan(
            &self,
            _index: &Index,
            roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            _observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            let _ = self.runs.lock().unwrap().send(roots.to_vec());
            ScanReport::default()
        }
    }

    fn counting_announce() -> (Arc<dyn Fn() + Send + Sync>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        (
            Arc::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
            }),
            count,
        )
    }

    fn source_with(lookup: &Arc<FakeLookup>) -> LocalSource {
        LocalSource::new(lookup.clone())
    }

    #[test]
    fn a_source_without_folders_needs_setup_and_reports_its_identity() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        assert_eq!(source.status().state, SourceState::NeedsSetup);
        assert_eq!(
            serde_json::to_value(source.info()).unwrap(),
            serde_json::json!({
                "key": "local",
                "kind": "local",
                "name": "Local files",
                "state": "needs_setup",
                "activity": { "kind": "none" },
                "caps": {
                    "search": true,
                    "library": true,
                    "favorites": true,
                    "lyrics": false,
                    "artwork": false,
                    "tag_editing": false,
                },
            })
        );
    }

    #[test]
    fn folders_follow_their_volumes_and_a_returning_drive_under_another_letter() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let source = source_with(&lookup);
        let music = folder(USB, "Music");
        source.set_roots(vec![music.clone()]);
        assert_eq!(source.status().state, SourceState::Ready);

        source.refresh_presence();
        lookup.detach(USB);
        source.refresh_presence();
        let status = source.status();
        assert_eq!(status.state, SourceState::Unavailable);
        assert!(status.message.is_some(), "unavailable says why");
        let views = source.folder_views();
        assert!(!views[0].present);
        assert_eq!(
            LocalRootDto::from(views[0].clone()).badge,
            LocalBadge::Usb,
            "the badge keeps the kind last seen while the drive is gone"
        );

        lookup.attach(drive(USB, "F:/", VolumeKind::Removable));
        source.refresh_presence();
        assert_eq!(source.status().state, SourceState::Ready);
        let path = source.folder_views()[0].path.clone().unwrap();
        assert!(path.to_string_lossy().starts_with('F'), "{path:?}");

        source.set_roots(Vec::new());
        assert_eq!(source.status().state, SourceState::NeedsSetup);
    }

    #[test]
    fn one_present_drive_keeps_the_source_ready() {
        let lookup = FakeLookup::with(vec![drive(DISK, "C:/", VolumeKind::Internal)]);
        let source = source_with(&lookup);
        source.set_roots(vec![folder(USB, "Music"), folder(DISK, "Music")]);
        source.refresh_presence();
        assert_eq!(source.status().state, SourceState::Ready);
        let views = source.folder_views();
        assert!(!views[0].present && views[1].present);
    }

    #[test]
    fn folder_counts_and_kinds_survive_a_change_of_folders_that_keeps_them() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let source = source_with(&lookup);
        source.set_roots(vec![folder(USB, "Music"), folder(USB, "Jazz")]);
        source.set_file_counts(vec![(root_key(&folder(USB, "Music")), 42)]);
        source.set_roots(vec![folder(USB, "Music")]);
        assert_eq!(source.folder_views()[0].files, 42);
    }

    #[test]
    fn reads_answer_that_the_library_is_still_opening() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        let track = TrackRef::parse("local:f3k9a").unwrap();
        assert_eq!(
            source
                .playback()
                .resolve(&track, Quality::High)
                .unwrap_err(),
            SourceError::Unavailable(OPENING.to_owned())
        );
        assert_eq!(
            source.library().err(),
            Some(SourceError::Unavailable(OPENING.to_owned()))
        );
    }

    #[tokio::test]
    async fn search_and_summaries_answer_the_opening_message_too() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        let track = TrackRef::parse("local:f3k9a").unwrap();
        assert_eq!(
            source
                .metadata()
                .track_summaries(&[track])
                .await
                .unwrap_err(),
            SourceError::Unavailable(OPENING.to_owned())
        );
        assert_eq!(
            source
                .as_search()
                .unwrap()
                .search("a", 5)
                .await
                .unwrap_err(),
            SourceError::Unavailable(OPENING.to_owned())
        );
    }

    #[test]
    fn a_local_db_that_cannot_be_opened_is_an_error_state_with_a_message() {
        let dir = temp_dir("cannot-open");
        let source = Arc::new(source_with(&FakeLookup::with(Vec::new())));
        let (announce, announced) = counting_announce();
        let (runs, _) = mpsc::channel();
        // The parent folder does not exist, so SQLite cannot create the file.
        open_library(
            &source,
            &dir.join("missing").join("local.db"),
            Arc::new(RecordingScan {
                runs: Mutex::new(runs),
            }),
            announce,
            false,
        );

        let status = source.status();
        assert_eq!(status.state, SourceState::Error);
        assert!(
            status
                .message
                .as_deref()
                .is_some_and(|message| message.contains("could not be opened")),
            "{status:?}"
        );
        assert!(matches!(
            source.library(),
            Err(SourceError::Unavailable(message)) if message.contains("could not be opened")
        ));
        assert_eq!(
            announced.load(Ordering::SeqCst),
            1,
            "the change is announced"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A scan that finds one new file the first time and nothing after.
    struct OneChange(AtomicUsize);

    impl ScanRunner for OneChange {
        fn scan(
            &self,
            _index: &Index,
            _roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            _observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            let first = self.0.fetch_add(1, Ordering::SeqCst) == 0;
            ScanReport {
                added: u64::from(first),
                ..ScanReport::default()
            }
        }
    }

    /// Counts the passes tag health makes, over no real index.
    struct CountingHealth(Arc<AtomicUsize>);

    impl HealthHost for CountingHealth {
        fn check(&self) -> Result<Option<oxitide_local::health::Report>, String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Some(oxitide_local::health::Report::default()))
        }

        fn ignores(&self) -> Vec<crate::library::tag_health::Ignore> {
            Vec::new()
        }

        fn changed(&self, _count: u32) {}
    }

    fn wait_for(condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "the condition never held");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn tag_health_recomputes_after_the_first_scan_and_after_each_change_to_the_index() {
        let dir = temp_dir("health-hooks");
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let source = Arc::new(source_with(&lookup));
        source.set_roots(vec![folder(USB, "Music")]);
        let passes = Arc::new(AtomicUsize::new(0));
        let timing = super::super::tag_health::Timing {
            quiet: Duration::from_millis(30),
            longest: Duration::from_millis(300),
        };
        source
            .attach_health_timed(Arc::new(CountingHealth(Arc::clone(&passes))), timing)
            .unwrap();
        let (announce, _) = counting_announce();

        // The first scan finds a file: one pass.
        open_library(
            &source,
            &dir.join("local.db"),
            Arc::new(OneChange(AtomicUsize::new(0))),
            announce,
            false,
        );
        wait_for(|| passes.load(Ordering::SeqCst) == 1);

        // A second scan that finds nothing is quiet.
        source.rescan_all().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(passes.load(Ordering::SeqCst), 1);

        // A tag job or restore ending, a folder removal or "forget missing" note it.
        for _ in 0..5 {
            source.index_changed();
        }
        wait_for(|| passes.load(Ordering::SeqCst) == 2);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(passes.load(Ordering::SeqCst), 2, "a burst is one pass");

        // Removing Local waits for a pass in flight and then stops them.
        source
            .stop_and_release(Duration::from_secs(5))
            .expect("released");
        source.index_changed();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(passes.load(Ordering::SeqCst), 2, "paused for the removal");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_the_library_attaches_the_catalog_and_scans_every_folder_once() {
        let dir = temp_dir("opens");
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let source = Arc::new(source_with(&lookup));
        source.set_roots(vec![folder(USB, "Music")]);
        let (runs_tx, runs_rx) = mpsc::channel();
        let (announce, announced) = counting_announce();

        open_library(
            &source,
            &dir.join("local.db"),
            Arc::new(RecordingScan {
                runs: Mutex::new(runs_tx),
            }),
            announce,
            false,
        );

        assert_eq!(source.status().state, SourceState::Ready);
        assert!(source.library().is_ok());
        assert_eq!(source.open_status(), Some(OpenStatus::Ready));
        let first = runs_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the first scan runs once the library is open");
        assert_eq!(first, vec![folder(USB, "Music")]);
        assert!(announced.load(Ordering::SeqCst) >= 1);
        source.shutdown();
        assert!(
            runs_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "no second scan was asked for"
        );
        drop(source);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_folder_is_checked_against_the_configured_ones_by_name() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let existing = vec![folder(USB, "Music/Rock")];
        let lookup: &(dyn VolumeLookup + Send + Sync) = lookup.as_ref();
        let same = check_new_root(&existing, &folder(USB, "Music/Rock"), lookup).unwrap_err();
        assert!(same.ends_with("is already a library folder"), "{same}");
        let inside =
            check_new_root(&existing, &folder(USB, "Music/Rock/Live"), lookup).unwrap_err();
        assert!(inside.contains("inside the library folder"), "{inside}");
        let around = check_new_root(&existing, &folder(USB, "Music"), lookup).unwrap_err();
        assert!(around.contains("contains the library folder"), "{around}");
        assert!(
            check_new_root(&existing, &folder(USB, "Music/Rockabilly"), lookup).is_ok(),
            "a shared prefix of text is not a shared folder"
        );
        assert!(check_new_root(&existing, &folder(DISK, "Music/Rock"), lookup).is_ok());
    }

    #[test]
    fn clashes_are_decided_per_volume_and_by_whole_components() {
        let existing = folder(USB, "Music/Rock");
        let cases = [
            (folder(USB, "Music/Rock"), Some(Clash::Same)),
            (folder(USB, "Music/Rock/Live"), Some(Clash::Inside)),
            (folder(USB, "Music"), Some(Clash::Around)),
            (folder(USB, "Music/Jazz"), None),
            (folder(USB, "Music/Rockabilly"), None),
            (folder(DISK, "Music/Rock"), None),
        ];
        for (new, expected) in cases {
            assert_eq!(
                clash(&existing, &new),
                expected,
                "for {}",
                new.path_in_volume
            );
        }
        assert_eq!(
            clash(&folder(USB, ""), &folder(USB, "Music")),
            Some(Clash::Inside),
            "the root of a drive contains every folder on it"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_folder_names_compare_without_case() {
        assert_eq!(
            clash(&folder(USB, "Music/Rock"), &folder(USB, "music/ROCK")),
            Some(Clash::Same)
        );
    }

    #[test]
    fn a_network_folder_is_refused_by_name() {
        let lookup = FakeLookup::with(Vec::new());
        let error = root_for(Path::new("//server/share/Music"), lookup.as_ref()).unwrap_err();
        assert!(error.contains("//server/share/Music"), "{error}");
        assert!(error.contains("network share"), "{error}");
    }

    #[tokio::test]
    async fn the_folder_picker_seam_chooses_a_root_or_nothing() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        assert_eq!(
            pick_root(&FixedPicker(None), lookup.clone(), Vec::new())
                .await
                .unwrap(),
            None,
            "a cancelled dialog adds nothing"
        );
        let picked = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music"))),
            lookup.clone(),
            Vec::new(),
        )
        .await
        .unwrap()
        .expect("a folder was picked");
        assert_eq!(picked.volume, folder(USB, "").volume);
        assert_eq!(picked.path_in_volume, "Music");
        assert!(matches!(
            pick_root(
                &FixedPicker(Some(PathBuf::from("//server/share"))),
                lookup,
                Vec::new()
            )
            .await,
            Err(message) if message.contains("network share")
        ));
    }

    #[tokio::test]
    async fn adding_a_folder_refuses_a_network_share_and_every_clash_by_name() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let existing = vec![folder(USB, "Music/Rock")];

        assert_eq!(
            pick_root(&FixedPicker(None), lookup.clone(), existing.clone())
                .await
                .unwrap(),
            None,
            "a cancelled dialog adds nothing"
        );
        let network = pick_root(
            &FixedPicker(Some(PathBuf::from("//server/share/Music"))),
            lookup.clone(),
            existing.clone(),
        )
        .await
        .unwrap_err();
        assert!(network.contains("network share"), "{network}");
        let same = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music/Rock"))),
            lookup.clone(),
            existing.clone(),
        )
        .await
        .unwrap_err();
        assert!(same.contains("already a library folder"), "{same}");
        let inside = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music/Rock/Live"))),
            lookup.clone(),
            existing.clone(),
        )
        .await
        .unwrap_err();
        assert!(inside.contains("inside the library folder"), "{inside}");
        let around = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music"))),
            lookup.clone(),
            existing.clone(),
        )
        .await
        .unwrap_err();
        assert!(around.contains("contains the library folder"), "{around}");
        let added = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music/Jazz"))),
            lookup,
            existing,
        )
        .await
        .unwrap()
        .expect("a folder that clashes with nothing is added");
        assert_eq!(added.path_in_volume, "Music/Jazz");
    }

    #[test]
    fn the_main_thread_refusal_agrees_with_the_blocking_check_and_names_stored_paths() {
        let lookup = FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]);
        let lookup: &(dyn VolumeLookup + Send + Sync) = lookup.as_ref();
        let existing = vec![folder(USB, "Music/Rock")];
        for new in [
            folder(USB, "Music/Rock"),
            folder(USB, "Music/Rock/Live"),
            folder(USB, "Music"),
            folder(USB, "Music/Jazz"),
            folder(DISK, "Music/Rock"),
        ] {
            assert_eq!(
                refuse_clash(&existing, &new).is_err(),
                check_new_root(&existing, &new, lookup).is_err(),
                "for {}",
                new.path_in_volume
            );
        }
        assert_eq!(
            refuse_clash(&existing, &folder(USB, "Music/Rock/Live")).unwrap_err(),
            "\"Music/Rock/Live\" is inside the library folder \"Music/Rock\""
        );
    }

    #[tokio::test]
    async fn blocking_work_runs_on_another_thread() {
        let here = std::thread::current().id();
        let there = blocking(|| std::thread::current().id()).await.unwrap();
        assert_ne!(here, there);
    }

    /// A volume table that records the thread each query ran on.
    struct RecordingLookup {
        inner: Arc<FakeLookup>,
        threads: Mutex<Vec<std::thread::ThreadId>>,
    }

    impl RecordingLookup {
        fn note(&self) {
            self.threads
                .lock()
                .unwrap()
                .push(std::thread::current().id());
        }
    }

    impl VolumeLookup for RecordingLookup {
        fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
            self.note();
            self.inner.volumes()
        }

        fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
            self.note();
            self.inner.locate(path)
        }
    }

    #[tokio::test]
    async fn the_volume_queries_of_adding_a_folder_leave_the_calling_thread() {
        let lookup = Arc::new(RecordingLookup {
            inner: FakeLookup::with(vec![drive(USB, "E:/", VolumeKind::Removable)]),
            threads: Mutex::new(Vec::new()),
        });
        let here = std::thread::current().id();
        let picked = pick_root(
            &FixedPicker(Some(PathBuf::from("E:/Music/Jazz"))),
            lookup.clone(),
            vec![folder(USB, "Music/Rock")],
        )
        .await
        .unwrap();
        assert!(picked.is_some());
        let queried_on = lookup.threads.lock().unwrap().clone();
        assert!(
            !queried_on.is_empty(),
            "the pick asked the OS about its volume"
        );
        assert!(
            queried_on.iter().all(|thread| *thread != here),
            "and none of those queries ran on the calling thread"
        );
    }

    #[test]
    fn a_root_id_is_stable_and_finds_its_folder_again() {
        let roots = [folder(USB, "Music"), folder(DISK, "Music")];
        let id = root_id(&roots[0]);
        assert_eq!(id, root_id(&folder(USB, "Music")), "the id is stable");
        assert_ne!(id, root_id(&roots[1]), "the volume is part of the id");
        assert_eq!(roots.iter().position(|root| root_id(root) == id), Some(0));
        assert_eq!(
            roots
                .iter()
                .position(|root| root_id(root) == "[\"nope\",\"x\"]"),
            None
        );
    }

    #[test]
    fn a_folder_row_has_the_documented_shape() {
        let dto = LocalRootDto {
            id: root_id(&folder(USB, "Music")),
            path: Some("E:\\Music".to_owned()),
            volume_label: Some("SOLO".to_owned()),
            badge: LocalBadge::Usb,
            available: true,
            track_count: 3,
            volume_id: USB.to_owned(),
            drive_markable: true,
            drive_marked: false,
        };
        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            serde_json::json!({
                "id": root_id(&folder(USB, "Music")),
                "path": "E:\\Music",
                "volume_label": "SOLO",
                "badge": "usb",
                "available": true,
                "track_count": 3,
                "volume_id": USB,
                "drive_markable": true,
                "drive_marked": false,
            })
        );
        assert_eq!(
            LocalBadge::of(Some(VolumeKind::Internal)),
            LocalBadge::ThisPc
        );
        assert_eq!(
            LocalBadge::of(Some(VolumeKind::Network)),
            LocalBadge::Unknown
        );
        assert_eq!(LocalBadge::of(None), LocalBadge::Unknown);
    }

    /// T51: which folders offer the drive mark, and which have it. The class is asked once
    /// per connected drive, never for one that is away.
    #[test]
    fn folder_rows_say_whether_their_drive_can_take_the_mark_and_has_it() {
        use oxitide_local::volume::{DriveClass, SeekPenalty};
        const SEEKS: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000e1}";
        const SILENT: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000e2}";
        const SSD: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000e3}";
        const CARD: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000e4}";
        const AWAY: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000e5}";
        let lookup = FakeLookup::with(vec![
            drive(SEEKS, "E:/", VolumeKind::Removable),
            drive(SILENT, "F:/", VolumeKind::Removable),
            drive(SSD, "G:/", VolumeKind::Removable),
            drive(CARD, "H:/", VolumeKind::Removable),
            drive(DISK, "C:/", VolumeKind::Internal),
            drive(AWAY, "I:/", VolumeKind::Removable),
        ]);
        lookup.set_class(SEEKS, DriveClass::ExternalDisk(SeekPenalty::Incurs));
        lookup.set_class(SILENT, DriveClass::ExternalDisk(SeekPenalty::Unknown));
        lookup.set_class(SSD, DriveClass::ExternalDisk(SeekPenalty::None));
        lookup.set_class(AWAY, DriveClass::ExternalDisk(SeekPenalty::Unknown));
        let source = source_with(&lookup);
        source.set_roots(vec![
            folder(SEEKS, "Music"),
            folder(SEEKS, "Jazz"),
            folder(SILENT, "Music"),
            folder(SSD, "Music"),
            folder(CARD, "Music"),
            folder(DISK, "Music"),
            folder(AWAY, "Music"),
        ]);
        source.refresh_presence();
        lookup.detach(AWAY);
        source.refresh_presence();
        let queries = || {
            lookup
                .class_queries
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        let before = queries();
        let marked = vec![VolumeId::from_stored(SEEKS), VolumeId::from_stored(AWAY)];
        let rows = root_rows(source.folder_views(), lookup.as_ref(), &marked);
        let fields: Vec<(&str, bool, bool)> = rows
            .iter()
            .map(|row| (row.volume_id.as_str(), row.drive_markable, row.drive_marked))
            .collect();
        assert_eq!(
            fields,
            [
                // A disk that seeks: offered, and marked on both of its folders.
                (SEEKS, true, true),
                (SEEKS, true, true),
                // One that does not say: offered.
                (SILENT, true, false),
                // An SSD that says so, a card, an internal drive: no switch.
                (SSD, false, false),
                (CARD, false, false),
                (DISK, false, false),
                // Away: no switch, the mark kept.
                (AWAY, false, true),
            ]
        );
        assert_eq!(
            queries() - before,
            5,
            "one query per connected drive, none for the away one"
        );
    }

    #[test]
    fn the_forget_report_maps_to_its_dto() {
        let dto = LocalForgetDto::from(ForgetReport {
            locations: 4,
            tracks: 2,
        });
        assert_eq!(
            dto,
            LocalForgetDto {
                locations: 4,
                tracks: 2,
                favorites: 0,
                playlist_entries: 0,
            }
        );
    }

    #[test]
    fn one_folder_change_runs_at_a_time() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        let first = source.begin_folder_change().unwrap();
        assert!(
            source.begin_folder_change().is_err(),
            "a second change waits for the first"
        );
        drop(first);
        assert!(
            source.begin_folder_change().is_ok(),
            "the next change starts once the first has ended"
        );
    }

    #[test]
    fn the_source_is_shared_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LocalSource>();
    }

    /// Records the paths it was asked to reveal, and opens nothing.
    #[derive(Default)]
    struct RecordingReveal(Mutex<Vec<PathBuf>>);

    impl FileReveal for RecordingReveal {
        fn reveal(&self, path: &Path) -> Result<(), String> {
            self.0.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }
    }

    /// Writes one 5-byte FLAC under `<mount>/Music` and indexes it in `<dir>/local.db`, as
    /// a scan would. Returns the track's ref.
    /// `explicit` is the advisory tag the file carries.
    fn indexed_flac_with(dir: &Path, mount: &Path, explicit: Option<bool>) -> TrackRef {
        fs::create_dir_all(mount.join("Music")).unwrap();
        fs::write(mount.join("Music").join("one.flac"), b"audio").unwrap();
        let tags = FileTags {
            title: Some("One".to_owned()),
            explicit,
            format: AudioFormat {
                codec: Some("flac".to_owned()),
                sample_rate: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: None,
            },
            duration: Duration::from_secs(200),
            ..FileTags::default()
        };
        let location = LocationKey {
            root: folder(USB, "Music"),
            relative_path: "one.flac".to_owned(),
        };
        let index = Index::open(dir.join("local.db"))
            .expect("open local.db")
            .index;
        index
            .add_location(NewLocation {
                location: location.clone(),
                size: 5,
                mtime: 1,
                tags: tags.clone(),
                art: None,
            })
            .expect("index the file");
        index
            .attach_audio_key(KeyedLocation {
                location,
                key: AudioKey::Packets(1),
                tags,
            })
            .expect("key the file");
        AudioKey::Packets(1).track_ref()
    }

    /// A Local source whose library holds `indexed_flac`, on a USB drive mounted at `mount`.
    fn source_over_one_file(
        dir: &Path,
        mount: &Path,
    ) -> (Arc<LocalSource>, Arc<FakeLookup>, TrackRef) {
        source_over_flac_with(dir, mount, None)
    }

    fn source_over_flac_with(
        dir: &Path,
        mount: &Path,
        explicit: Option<bool>,
    ) -> (Arc<LocalSource>, Arc<FakeLookup>, TrackRef) {
        let track = indexed_flac_with(dir, mount, explicit);
        let lookup = FakeLookup::with(vec![drive(
            USB,
            &mount.display().to_string(),
            VolumeKind::Removable,
        )]);
        let source = Arc::new(source_with(&lookup));
        source.set_roots(vec![folder(USB, "Music")]);
        open_without_scanning(&source, &dir.join("local.db"));
        (source, lookup, track)
    }

    /// A copy of a track on the USB folder, for a hand-made track.
    fn copy_at(relative_path: &str, primary: bool, available: bool) -> LocalLocation {
        LocalLocation {
            root: folder(USB, "Music"),
            relative_path: relative_path.to_owned(),
            track: None,
            size: 5,
            mtime: 1,
            available,
            primary,
            title: None,
            artist: None,
            album: None,
            album_title: None,
            album_artist: None,
            compilation: false,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: None,
            genres: Vec::new(),
            replay_gain: ReplayGain::default(),
            explicit: None,
            has_lyrics: false,
            art: None,
            art_origin: None,
        }
    }

    #[test]
    fn a_track_file_is_its_primary_copy_while_its_drive_is_connected() {
        let dir = temp_dir("track-file-connected");
        let mount = dir.join("drive");
        let (source, _lookup, track) = source_over_one_file(&dir, &mount);
        let file = block_on(track_file(Arc::clone(&source), track)).unwrap();
        assert!(file.connected);
        assert_eq!(
            file.path.map(PathBuf::from),
            Some(mount.join("Music").join("one.flac"))
        );
        assert_eq!(file.badge, LocalBadge::Usb);
        assert_eq!(file.volume_label.as_deref(), Some("SOLO"));
        assert_eq!(file.size_bytes, 5);
        assert_eq!(file.format.codec.as_deref(), Some("flac"));
        assert_eq!(file.duration_secs, 200);
        assert_eq!(file.copies, 1);
        source.shutdown();
    }

    #[test]
    fn a_track_file_on_a_drive_that_is_away_has_no_path_and_keeps_what_the_index_knows() {
        let dir = temp_dir("track-file-away");
        let mount = dir.join("drive");
        let (source, lookup, track) = source_over_one_file(&dir, &mount);
        block_on(track_file(Arc::clone(&source), track.clone())).unwrap();
        lookup.detach(USB);
        let file = block_on(track_file(Arc::clone(&source), track)).unwrap();
        assert!(!file.connected);
        assert_eq!(file.path, None);
        assert_eq!(file.badge, LocalBadge::Usb, "the kind last seen");
        assert_eq!(
            file.volume_label.as_deref(),
            Some("SOLO"),
            "the label last seen"
        );
        assert_eq!(file.size_bytes, 5, "the index still knows the size");
        assert_eq!(file.copies, 1);
        source.shutdown();
    }

    /// V2-D13: the lyrics lookup gets the primary copy's path while the drive is
    /// connected, and no path once it is away; a track the index does not know gets
    /// the empty answer. The flag and the copy's state come from the index.
    #[test]
    fn a_tracks_lyrics_file_has_a_path_only_while_its_drive_is_connected() {
        let dir = temp_dir("lyrics-file");
        let mount = dir.join("drive");
        let (source, lookup, track) = source_over_one_file(&dir, &mount);
        let file = block_on(lyrics_file(Arc::clone(&source), track.clone()));
        assert_eq!(file.path, Some(mount.join("Music").join("one.flac")));
        assert!(!file.may_embed, "not an MP3 and has_lyrics is off");
        assert_eq!(file.copy_stamp, copy_stamp(5, 1));
        assert_ne!(
            file.copy_stamp,
            copy_stamp(5, 2),
            "a new mtime is a new state"
        );
        lookup.detach(USB);
        let away = block_on(lyrics_file(Arc::clone(&source), track));
        assert_eq!(away.path, None);
        assert_eq!(
            away.copy_stamp, file.copy_stamp,
            "the index still knows the copy"
        );
        let unknown = TrackRef::new("local", "unknown").unwrap();
        assert_eq!(
            block_on(lyrics_file(Arc::clone(&source), unknown)),
            LocalLyricsFile::default()
        );
        source.shutdown();
    }

    /// V2-D13: reads that return rows note their explicit flags for the content
    /// filters, with nothing fetched and nothing asked per row.
    #[test]
    fn rows_a_read_returns_note_their_explicit_flag_for_the_filters() {
        let query = || oxitide_core::TrackQuery {
            sort: oxitide_core::TrackSort::Title,
            direction: oxitide_core::SortDirection::Ascending,
            album: None,
            artist: None,
            filter: None,
            genres: Vec::new(),
            page: Page {
                offset: 0,
                limit: 10,
            },
        };
        for (tag, expected) in [
            (Some(true), Some(true)),
            (Some(false), Some(false)),
            (None, None),
        ] {
            let dir = temp_dir("explicit-noted");
            let (source, _lookup, track) = source_over_flac_with(&dir, &dir.join("drive"), tag);
            let flags = Arc::new(TrackFlagsStore::start(None));
            source.set_flags(Arc::clone(&flags));
            assert_eq!(flags.get(&track), None, "nothing is known before a read");

            let summaries = block_on(Metadata::track_summaries(
                &*source,
                std::slice::from_ref(&track),
            ))
            .unwrap();
            assert_eq!(summaries[0].as_ref().unwrap().explicit, expected);
            assert_eq!(flags.get(&track).and_then(|entry| entry.explicit), expected);
            assert_eq!(flags.get(&track).and_then(|entry| entry.ai), None);

            // Every read that returns the row notes it, the list read too; and a
            // read of a row whose flag changed replaces what was noted.
            flags.record_local_explicit([(&track, Some(!expected.unwrap_or(false)))]);
            let page = block_on(Library::tracks(&*source, &query())).unwrap();
            assert_eq!(page.items.len(), 1);
            assert_eq!(flags.get(&track).and_then(|entry| entry.explicit), expected);
            source.shutdown();
        }
    }

    #[test]
    fn copies_count_the_available_locations_and_the_primary_is_the_one_marked() {
        let dir = temp_dir("track-file-copies");
        let (source, _lookup, _track) = source_over_one_file(&dir, &dir.join("drive"));
        let library = source.library().unwrap();
        let found = LocalTrack {
            track: AudioKey::Packets(7).track_ref(),
            format: AudioFormat::default(),
            duration: Duration::from_secs(1),
            locations: vec![
                copy_at("gone/one.flac", true, false),
                copy_at("kept/one.flac", false, true),
            ],
        };
        let file = describe(&source, &library.catalog, &found).unwrap();
        assert_eq!(file.copies, 1, "an unavailable primary is not counted");
        assert_eq!(
            file.path.map(PathBuf::from),
            Some(
                dir.join("drive")
                    .join("Music")
                    .join("gone")
                    .join("one.flac")
            ),
            "the path is the marked primary's, whatever the copies say"
        );
        let empty = LocalTrack {
            locations: Vec::new(),
            ..found
        };
        assert!(describe(&source, &library.catalog, &empty).is_err());
        source.shutdown();
    }

    #[test]
    fn show_in_folder_reveals_the_primary_copy_only_while_it_is_there_on_a_connected_drive() {
        let dir = temp_dir("show-in-folder");
        let mount = dir.join("drive");
        let (source, lookup, track) = source_over_one_file(&dir, &mount);
        let reveal = Arc::new(RecordingReveal::default());
        let seam: Arc<dyn FileReveal> = reveal.clone();
        block_on(show_in_folder(
            Arc::clone(&source),
            track.clone(),
            Arc::clone(&seam),
        ))
        .unwrap();
        assert_eq!(
            *reveal.0.lock().unwrap(),
            vec![mount.join("Music").join("one.flac")]
        );

        lookup.detach(USB);
        let refused = block_on(show_in_folder(
            Arc::clone(&source),
            track,
            Arc::clone(&seam),
        ))
        .unwrap_err();
        assert_eq!(refused, FILE_DRIVE_AWAY);
        assert_eq!(
            reveal.0.lock().unwrap().len(),
            1,
            "nothing is revealed while the drive is away"
        );
        source.shutdown();
    }

    #[test]
    fn show_in_folder_refuses_a_file_that_is_no_longer_on_its_drive() {
        let dir = temp_dir("show-gone");
        let mount = dir.join("drive");
        let (source, _lookup, track) = source_over_one_file(&dir, &mount);
        fs::remove_file(mount.join("Music").join("one.flac")).unwrap();
        let reveal = Arc::new(RecordingReveal::default());
        let refused =
            block_on(show_in_folder(Arc::clone(&source), track, reveal.clone())).unwrap_err();
        assert_eq!(refused, FILE_GONE);
        assert!(reveal.0.lock().unwrap().is_empty());
        source.shutdown();
    }

    #[test]
    fn a_tidal_ref_and_an_unknown_local_ref_are_each_refused_by_name() {
        let dir = temp_dir("track-file-refused");
        let (source, _lookup, _track) = source_over_one_file(&dir, &dir.join("drive"));
        let tidal = TrackRef::parse("tidal:42").unwrap();
        assert_eq!(
            block_on(track_file(Arc::clone(&source), tidal.clone())).unwrap_err(),
            "tidal:42 is not a local track"
        );
        let reveal: Arc<dyn FileReveal> = Arc::new(RecordingReveal::default());
        assert_eq!(
            block_on(show_in_folder(
                Arc::clone(&source),
                tidal,
                Arc::clone(&reveal)
            ))
            .unwrap_err(),
            "tidal:42 is not a local track"
        );
        let unknown = AudioKey::Packets(999).track_ref();
        assert_eq!(
            block_on(track_file(Arc::clone(&source), unknown.clone())).unwrap_err(),
            format!("{unknown} is not in the local library")
        );
        source.shutdown();
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// A Local source over a fixture's index and library, as the startup wiring
    /// leaves them: `local.db` open, `library.db` attached.
    fn source_over(fixture: &Fixture) -> LocalSource {
        let source = source_with(&FakeLookup::with(Vec::new()));
        source.attach(
            LocalLibrary {
                catalog: fixture.catalog(),
            },
            OpenStatus::Ready,
        );
        source.attach_library(Arc::downgrade(&fixture.store()));
        source
    }

    #[test]
    fn favorites_answer_that_the_library_is_still_opening_then_its_open_failure() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        assert_eq!(
            block_on(source.favorite_refs()).unwrap_err(),
            SourceError::Unavailable("the library is still opening".to_owned())
        );
        source.fail_library("the library could not be opened: a bad file".to_owned());
        assert_eq!(
            block_on(source.favorite_refs()).unwrap_err(),
            SourceError::Unavailable("the library could not be opened: a bad file".to_owned())
        );
        assert_eq!(
            block_on(source.set_track(&TrackRef::parse("local:ab").unwrap(), true)).unwrap_err(),
            SourceError::Unavailable("the library could not be opened: a bad file".to_owned())
        );
    }

    #[test]
    fn favorites_answer_closed_once_the_library_is_dropped() {
        let scratch = Scratch::new("local-favorites-closed");
        let library = Arc::new(open(&scratch.layout(), day(0)).expect("open library.db"));
        let source = source_with(&FakeLookup::with(Vec::new()));
        source.attach_library(Arc::downgrade(&library));
        assert!(block_on(source.favorite_refs()).is_ok());

        drop(library);
        assert_eq!(
            block_on(source.favorite_refs()).unwrap_err(),
            SourceError::Unavailable("the library is not open".to_owned())
        );
    }

    #[test]
    fn local_favorites_store_tracks_and_removals_while_local_db_is_not_open() {
        let scratch = Scratch::new("local-favorites-no-local-db");
        let library = Arc::new(open(&scratch.layout(), day(0)).expect("open library.db"));
        let source = source_with(&FakeLookup::with(Vec::new()));
        source.attach_library(Arc::downgrade(&library));
        let track = TrackRef::parse("local:ab").unwrap();

        block_on(source.set_track(&track, true)).expect("a track needs no local.db");
        assert_eq!(
            block_on(source.favorite_refs()).unwrap().tracks,
            vec![track.clone()]
        );
        assert_eq!(
            block_on(source.set_album(&AlbumRef::parse("local:cd").unwrap(), true)).unwrap_err(),
            SourceError::Unavailable("the local library is still opening".to_owned()),
            "an album's anchors come from local.db"
        );
        block_on(source.set_track(&track, false)).expect("clear");
        assert!(block_on(source.favorite_refs()).unwrap().tracks.is_empty());
    }

    #[test]
    fn a_scan_in_progress_keeps_a_stale_album_as_stored_and_an_idle_index_re_finds_it() {
        let fixture = Fixture::new("local-favorites-scan");
        for number in 1_u32..=5 {
            at(
                &fixture,
                &format!("Old/{number}.flac"),
                u128::from(number),
                "Old",
                number,
            );
        }
        let source = source_over(&fixture);
        let old = fixture.album_of(1);
        block_on(source.set_album(&old, true)).expect("album");

        for number in 1_u32..=5 {
            fixture.put(
                &format!("Old/{number}.flac"),
                u128::from(number),
                &Meta::of("Artist", "New", number),
            );
        }
        let new = fixture.album_of(1);

        source.set_activity(SourceActivity::Scanning { done: 1, total: 5 });
        assert_eq!(
            block_on(source.favorite_refs()).unwrap().albums,
            vec![old.clone()],
            "mid-scan the rows are answered as stored"
        );
        source.set_activity(SourceActivity::None);
        assert_eq!(
            block_on(source.favorite_refs()).unwrap().albums,
            vec![new],
            "an idle index re-finds the album"
        );
    }

    #[test]
    fn releasing_the_index_stops_the_scan_and_lets_the_file_go() {
        let dir = temp_dir("release");
        let database = dir.join(DATABASE_FILE_NAME);
        let source = Arc::new(source_with(&FakeLookup::with(Vec::new())));
        open_without_scanning(&source, &database);
        assert!(source.library().is_ok(), "the catalog is attached");

        source
            .stop_and_release(Duration::from_secs(5))
            .expect("released");
        assert!(source.library().is_err(), "reads have no catalog any more");
        assert_eq!(
            source.require_host().err().as_deref(),
            Some(RESTART_FOR_LOCAL),
            "the scan does not start again in this process"
        );
        assert_eq!(source.status().state, SourceState::Error);

        delete_index_files(&database).expect("nothing holds local.db open");
        assert!(!database.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_read_still_holding_the_catalog_keeps_the_scan_and_the_catalog_in_place() {
        let dir = temp_dir("release-held");
        let database = dir.join(DATABASE_FILE_NAME);
        let source = Arc::new(source_with(&FakeLookup::with(Vec::new())));
        open_without_scanning(&source, &database);
        let held = source.library().expect("the catalog");

        assert!(
            source.stop_and_release(Duration::from_millis(40)).is_err(),
            "a held catalog refuses the release"
        );
        assert!(source.library().is_ok(), "the catalog is back in place");
        assert!(source.require_host().is_ok(), "the scan thread still runs");

        drop(held);
        source
            .stop_and_release(Duration::from_secs(5))
            .expect("released once no read holds it");
        delete_index_files(&database).expect("free to delete");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn removal_waits_for_the_open_and_absence_reads_the_last_look() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        assert_eq!(
            source.removal_ready(),
            Err(OPENING.to_owned()),
            "not while the startup open runs"
        );
        source.fail_open("the local library could not be opened: boom".to_owned());
        assert!(
            source.removal_ready().is_ok(),
            "a failed open can be removed"
        );

        source.set_roots(vec![folder(USB, "Music")]);
        assert!(
            !source.any_folder_absent(),
            "a folder not looked at yet counts as present"
        );
        source.note_volume(&folder(USB, "Music"), None);
        assert!(source.any_folder_absent());
        source.note_volume(
            &folder(USB, "Music"),
            Some(&drive(USB, "E:", VolumeKind::Removable)),
        );
        assert!(!source.any_folder_absent());
    }

    #[test]
    fn deleting_the_index_takes_its_sidecars_and_tolerates_their_absence() {
        let dir = temp_dir("delete-index");
        let database = dir.join(DATABASE_FILE_NAME);
        let names = [DATABASE_FILE_NAME, "local.db-wal", "local.db-shm"];
        for name in names {
            fs::write(dir.join(name), b"x").expect("a file");
        }
        delete_index_files(&database).expect("removed");
        for name in names {
            assert!(!dir.join(name).exists(), "{name} is gone");
        }
        delete_index_files(&database).expect("nothing left is not an error");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn local_reports_the_favorites_capability() {
        let source = source_with(&FakeLookup::with(Vec::new()));
        assert!(source.capabilities().favorites);
        assert!(source.info().caps.favorites);
    }
}
