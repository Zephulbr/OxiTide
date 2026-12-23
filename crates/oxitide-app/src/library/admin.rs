//! Library administration for the Settings and notice UI (V2 M4, T26; V2-D31,
//! V2-D36, V2-D38): the notices at start, the backup sets and their restore, and
//! the dismissal of the `library.db` warning. `library.db` is opened, backed up and
//! restored only on a plain thread (V2-D23), so the functions here are the parts
//! the commands call from such a thread.

use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use oxitide_core::SourceState;
use oxitide_local::index::OpenStatus;
use serde::{Deserialize, Serialize};

use super::backup::{self, BackupSet, Counts, Lock, Reason, Subject, LIBRARY_FILE};
use super::parts::{self, Backup, Choice, Contents, Current, Held, RestorePlanDto};
use super::{
    clear_marker, dismiss_warning, earlier, open, playlists, publish_open, restore,
    retention_protection, rfc3339_utc, Error, Layout, Library, LibraryStatus, LibraryWarning,
    Protection,
};
use crate::history;
use crate::migrate;
use crate::session;
use crate::sources::{SourceInfo, TIDAL_KEY};
use crate::state::AppState;

/// How long a restore waits for the reads still holding the library to finish.
pub(crate) const RESTORE_WAIT: Duration = Duration::from_secs(5);
/// How often that wait looks again.
const WAIT_STEP: Duration = Duration::from_millis(20);

/// Restarts the app after a restore (V2-D31). The app's implementation never
/// returns: `AppHandle::restart` ends the process. A test records the call.
pub trait Relaunch {
    fn relaunch(&self);
}

impl Relaunch for tauri::AppHandle {
    fn relaunch(&self) {
        self.restart();
    }
}

/// Runs `work` on a plain thread and waits for its answer. The `library.db` work
/// refuses the async runtime and its blocking pool (V2-D23), and a `rusqlite` call
/// does not belong on an async worker either.
pub(crate) async fn on_plain_thread<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (reply, answer) = tokio::sync::oneshot::channel();
    thread::Builder::new()
        .name("oxitide-library-admin".to_owned())
        .spawn(move || {
            let _ = reply.send(work());
        })
        .map_err(|error| format!("the library task could not start: {error}"))?;
    answer
        .await
        .map_err(|_| "the library task stopped before it answered".to_owned())
}

/// What the notices show (V2-D31, V2-D36). Pure data: the UI decides the wording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoticesDto {
    /// The `library.db` warning, or the open failure; `None` once dismissed.
    pub library: Option<LibraryNotice>,
    /// `local.db` was rebuilt when it was opened.
    pub local_db: Option<LocalDbNotice>,
    /// TIDAL is signed out while another source is enabled (V2-D36): the reminder
    /// shown on every start.
    pub tidal_signed_out: bool,
}

/// What happened to `library.db` when it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LibraryNotice {
    /// Written by a newer build: moved aside, and the library started empty.
    Newer { found: u32, supported: u32 },
    /// Restored from the set `set`, taken at `backup_at` (RFC 3339, UTC).
    Restored {
        reason: String,
        backup_at: String,
        set: String,
    },
    /// Damaged and not restorable: the library started empty.
    Lost { reason: String },
    /// `library.db` could not be opened at all.
    Failed { message: String },
}

/// What happened to `local.db` when it was opened, when it was rebuilt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalDbNotice {
    RebuiltNewer { found: u32, supported: u32 },
    RebuiltCorrupt { reason: String },
}

/// The notices as they stand now. Memory only: no file is read.
pub fn notices(state: &AppState) -> NoticesDto {
    let library = if state.library_notice_dismissed() {
        None
    } else {
        library_notice(state)
    };
    NoticesDto {
        library,
        local_db: state
            .sources
            .local()
            .and_then(|local| local_db_notice(local.open_status())),
        tidal_signed_out: tidal_signed_out(&state.sources.infos()),
    }
}

fn library_notice(state: &AppState) -> Option<LibraryNotice> {
    let status = state
        .library
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match &*status {
        LibraryStatus::Open(library) => library.warning().map(notice_of),
        LibraryStatus::Failed(message) => Some(LibraryNotice::Failed {
            message: message.clone(),
        }),
        LibraryStatus::NotReady => None,
    }
}

fn notice_of(warning: &LibraryWarning) -> LibraryNotice {
    match warning {
        LibraryWarning::Newer {
            found, supported, ..
        } => LibraryNotice::Newer {
            found: *found,
            supported: *supported,
        },
        LibraryWarning::Restored {
            reason,
            set,
            backup_at,
            ..
        } => LibraryNotice::Restored {
            reason: reason.clone(),
            backup_at: rfc3339_utc(*backup_at),
            set: set.clone(),
        },
        LibraryWarning::Lost { reason, .. } => LibraryNotice::Lost {
            reason: reason.clone(),
        },
    }
}

fn local_db_notice(status: Option<OpenStatus>) -> Option<LocalDbNotice> {
    match status? {
        OpenStatus::Ready => None,
        OpenStatus::RebuiltNewer {
            found, supported, ..
        } => Some(LocalDbNotice::RebuiltNewer { found, supported }),
        OpenStatus::RebuiltCorrupt { reason, .. } => Some(LocalDbNotice::RebuiltCorrupt { reason }),
    }
}

/// TIDAL is signed out and some other source is enabled (V2-D36).
fn tidal_signed_out(infos: &[SourceInfo]) -> bool {
    let signed_out = infos
        .iter()
        .any(|info| info.key.as_str() == TIDAL_KEY && info.state == SourceState::SignedOut);
    let other_enabled = infos
        .iter()
        .any(|info| info.key.as_str() != TIDAL_KEY && info.state != SourceState::Disabled);
    signed_out && other_enabled
}

/// The Backups section (BK-D13): every set, and the problem that stands, when one does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupsDto {
    /// This build's version: a set names its own only when it differs.
    pub app_version: &'static str,
    /// Newest first.
    pub sets: Vec<BackupSetDto>,
    pub problem: Option<ProblemDto>,
    /// How many daily sets and sets from before a change are kept.
    pub kept_daily: usize,
    pub kept_before_change: usize,
}

/// A problem with the playlists and favorites (BK-D17): the degraded marker stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemDto {
    /// RFC 3339, UTC; `None` when the marker does not say.
    pub since: Option<String>,
    /// The newest set from before it that restores.
    pub restore_from: Option<String>,
}

/// One backup set as Settings lists it (V2-D31, BK-D13). An unreadable set is listed and
/// marked, never hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupSetDto {
    pub name: String,
    pub reason: Option<String>,
    /// The playlist it was taken before deleting.
    pub subject: Option<Subject>,
    /// RFC 3339, UTC.
    pub created_at: Option<String>,
    pub app_version: Option<String>,
    pub counts: Option<Counts>,
    /// The plays in its history; `None` when it holds none.
    pub plays: Option<u64>,
    pub bytes: u64,
    pub readable: bool,
    /// Why the set would not restore, when it would not.
    pub problem: Option<String>,
    /// Why it cannot be deleted, when it cannot (BK-D15).
    pub lock: Option<Lock>,
    /// Taken after the problem that stands began.
    pub after_problem: bool,
}

/// Every backup set, each checked the way `restore` checks it. Reads the copies, so it
/// runs on a plain thread.
pub fn backups(layout: &Layout) -> BackupsDto {
    let sets = backup::list_sets(layout);
    let problems: Vec<Option<String>> = sets
        .iter()
        .map(|set| restore::check_set(set).err())
        .collect();
    let restores = |set: &BackupSet| {
        sets.iter()
            .position(|other| other.name == set.name)
            .is_some_and(|index| problems[index].is_none())
    };
    let locks = backup::locks(layout, &sets, restores);
    let protection = retention_protection(layout);
    let before = |set: &BackupSet| {
        set.created_at
            .is_some_and(|created| !protection.may_delete(created))
    };
    let problem = (protection != Protection::Absent).then(|| ProblemDto {
        since: match protection {
            Protection::Since(since) => Some(rfc3339_utc(since)),
            _ => None,
        },
        restore_from: sets
            .iter()
            .find(|set| before(set) && restores(set))
            .map(|set| set.name.clone()),
    });
    let listed = sets
        .iter()
        .zip(problems.iter().zip(locks))
        .map(|(set, (unreadable, lock))| {
            let manifest = set.manifest.as_ref();
            BackupSetDto {
                name: set.name.clone(),
                reason: manifest
                    .map(|manifest| manifest.reason.clone())
                    .or_else(|| set.reason.map(|reason| reason.as_str().to_owned())),
                subject: manifest.and_then(|manifest| manifest.subject.clone()),
                created_at: manifest
                    .map(|manifest| manifest.created_at.clone())
                    .or_else(|| set.created_at.map(rfc3339_utc)),
                app_version: manifest.map(|manifest| manifest.app_version.clone()),
                counts: manifest.map(|manifest| manifest.counts),
                plays: plays_in(set),
                bytes: backup::folder_bytes(&set.path),
                readable: unreadable.is_none(),
                problem: unreadable.clone(),
                lock,
                after_problem: problem.is_some() && set.created_at.is_some() && !before(set),
            }
        })
        .collect();
    BackupsDto {
        app_version: env!("CARGO_PKG_VERSION"),
        sets: listed,
        problem,
        kept_daily: backup::DAILY_KEPT,
        kept_before_change: backup::PRE_OPERATION_KEPT,
    }
}

/// The lines of the set's `history.jsonl`: one play each.
fn plays_in(set: &BackupSet) -> Option<u64> {
    let bytes = std::fs::read(set.path.join("history.jsonl")).ok()?;
    let lines = bytes.split(|byte| *byte == b'\n');
    u64::try_from(lines.filter(|line| !line.is_empty()).count()).ok()
}

/// A set the user asked for (*Back up now*, BK-D13). A plain-thread call. The live queue
/// and history are written out first, so the set is of now.
pub fn back_up_now(state: &AppState, layout: &Layout, now: SystemTime) -> Result<String, String> {
    state.library()?;
    settle(state);
    backup::take_set(layout, Reason::Manual, now)
        .map(|set| set.name)
        .map_err(|error| error.to_string())
}

/// Writes out what the app still holds in memory: the queue's last change and the plays
/// waiting to be appended.
fn settle(state: &AppState) {
    if let Some(saver) = state.session_saver() {
        saver.flush_now();
    }
    if let Some(history) = state.history() {
        let _ = history.all();
    }
}

fn find_set(layout: &Layout, name: &str) -> Result<BackupSet, String> {
    backup::list_sets(layout)
        .into_iter()
        .find(|set| set.name == name)
        .ok_or_else(|| Error::NoSet(name.to_owned()).to_string())
}

/// The folder of a set, for *Show in folder*.
pub fn set_folder(layout: &Layout, name: &str) -> Result<std::path::PathBuf, String> {
    find_set(layout, name).map(|set| set.path)
}

/// What deleting a set would lose (BK-D16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletePlanDto {
    /// The playlists in the set.
    pub playlists: u32,
    /// Those of them that are nowhere else: not in the playlists, not in Recently
    /// deleted, not in another set that restores.
    pub last_copies: Vec<Subject>,
    /// Where the playlist the set is about still is.
    pub subject: Option<ElsewhereDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ElsewhereDto {
    pub name: String,
    pub here: bool,
    /// When it leaves Recently deleted, while it is there. Unix milliseconds, UTC.
    pub until: Option<i64>,
    /// How many other sets that restore hold it.
    pub other_backups: u32,
}

/// What the delete confirmation says about `set`. A plain-thread call.
pub fn delete_plan(state: &AppState, layout: &Layout, set: &str) -> Result<DeletePlanDto, String> {
    let set = find_set(layout, set)?;
    // A damaged set has nothing that could be brought back.
    let Ok(held) = contents_of(&set) else {
        return Ok(DeletePlanDto {
            playlists: 0,
            last_copies: Vec::new(),
            subject: None,
        });
    };
    let now = current_contents(state)?;
    let others: Vec<Contents> = backup::list_sets(layout)
        .iter()
        .filter(|other| other.name != set.name && restore::check_set(other).is_ok())
        .filter_map(|other| contents_of(other).ok())
        .collect();
    let elsewhere = |id: &str, name: &str| {
        let mine = now
            .iter()
            .flat_map(|contents| &contents.playlists)
            .find(|playlist| playlist.id == id);
        ElsewhereDto {
            name: name.to_owned(),
            here: mine.is_some_and(|playlist| playlist.deleted_at.is_none()),
            until: mine
                .and_then(|playlist| playlist.deleted_at)
                .map(playlists::kept_until),
            other_backups: u32::try_from(
                others
                    .iter()
                    .filter(|contents| contents.live().any(|playlist| playlist.id == id))
                    .count(),
            )
            .unwrap_or(u32::MAX),
        }
    };
    let last_copies = held
        .live()
        .filter(|playlist| {
            let place = elsewhere(&playlist.id, &playlist.name);
            !place.here && place.until.is_none() && place.other_backups == 0
        })
        .map(|playlist| Subject {
            id: playlist.id.clone(),
            name: playlist.name.clone(),
        })
        .collect();
    Ok(DeletePlanDto {
        playlists: u32::try_from(held.live().count()).unwrap_or(u32::MAX),
        last_copies,
        subject: set
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.subject.as_ref())
            .map(|subject| elsewhere(&subject.id, &subject.name)),
    })
}

/// Deletes a set that is not locked (BK-D15, BK-D16). A plain-thread call.
pub fn delete_set(layout: &Layout, set: &str) -> Result<(), String> {
    backup::delete_named(layout, set, |set| restore::check_set(set).is_ok())
        .map_err(|error| error.to_string())
}

// ---- Restoring part by part (BK-D7 to BK-D12) ----------------------------------

/// What a restore reads: a backup set, or a copy of the 1.x data by its folder's name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Origin {
    Set(String),
    Earlier(String),
}

fn contents_of(set: &BackupSet) -> Result<Contents, Error> {
    let path = set.path.join(LIBRARY_FILE);
    backup::open_read_only(&path)
        .and_then(|connection| parts::read_contents(&connection))
        .map_err(|source| Error::sqlite(&path, source))
}

/// The playlists and favorites the app has now, or `None` when `library.db` is not open.
fn current_contents(state: &AppState) -> Result<Option<Contents>, String> {
    let Ok(library) = state.library() else {
        return Ok(None);
    };
    library
        .read_blocking(parts::read_contents)
        .map(Some)
        .map_err(|error| error.to_string())
}

/// Reads a backup's text files, given as `(name, bytes)`, into its parts.
fn read_backup(
    created_at: Option<String>,
    subject: Option<Subject>,
    library: Held<Contents>,
    file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    whole: bool,
) -> Result<Backup, String> {
    let text = |name: &str| -> Result<Held<String>, String> {
        Ok(match file(name)? {
            None => Held::Absent,
            Some(bytes) => String::from_utf8(bytes).map_or(Held::Unreadable, Held::Is),
        })
    };
    let history = match text("history.jsonl")? {
        Held::Is(text) => match history::parse_lines(&text) {
            records if !records.is_empty() => Held::Is(records),
            _ if text.trim().is_empty() => Held::Absent,
            _ => Held::Unreadable,
        },
        Held::Absent => Held::Absent,
        Held::Unreadable => Held::Unreadable,
    };
    let queue = match text("session.json")? {
        Held::Is(text) => session::parse(&text).map_or(Held::Unreadable, Held::Is),
        Held::Absent => Held::Absent,
        Held::Unreadable => Held::Unreadable,
    };
    let parked = match text("session.parked.json")? {
        Held::Is(text) => session::parse(&text).ok(),
        _ => None,
    };
    let config = match text("config.toml")? {
        Held::Is(text) if crate::config::Config::parse(&text).is_err() => Held::Unreadable,
        other => other,
    };
    Ok(Backup {
        created_at,
        subject,
        library,
        history,
        queue,
        parked,
        config,
        whole,
    })
}

/// Reads and checks what `origin` names. Nothing is written.
fn load(layout: &Layout, data_root: Option<&Path>, origin: &Origin) -> Result<Backup, String> {
    match origin {
        Origin::Set(name) => {
            let set = find_set(layout, name)?;
            restore::check_set(&set)?;
            let manifest = set
                .manifest
                .clone()
                .ok_or_else(|| "the manifest is missing or does not read".to_owned())?;
            let contents = contents_of(&set).map_err(|error| error.to_string())?;
            let file = |name: &str| {
                if manifest.files.iter().any(|entry| entry.name == name) {
                    restore::verify_entry(&set.path, name, &manifest)
                        .map(Some)
                        .map_err(|error| error.to_string())
                } else {
                    Ok(None)
                }
            };
            read_backup(
                Some(manifest.created_at.clone()),
                manifest.subject.clone(),
                Held::Is(contents),
                file,
                true,
            )
        }
        Origin::Earlier(name) => {
            let root = data_root.ok_or_else(|| "no data folder is available".to_owned())?;
            if !name.starts_with(migrate::BACKUP_PREFIX) {
                return Err("only the 1.x copy can be brought in".to_owned());
            }
            let dir = earlier::folder(root, name).map_err(|error| error.to_string())?;
            let manifest = migrate::verify_backup(&dir)?;
            let file = |name: &str| {
                if manifest.files.iter().any(|entry| entry.path == name) {
                    std::fs::read(dir.join(name))
                        .map(Some)
                        .map_err(|error| error.to_string())
                } else {
                    Ok(None)
                }
            };
            read_backup(
                Some(manifest.created_at.clone()),
                None,
                Held::Absent,
                file,
                false,
            )
        }
    }
}

fn protected_path<'a>(layout: &'a Layout, name: &str) -> Option<&'a Path> {
    layout
        .protected
        .iter()
        .find(|file| file.name == name)
        .map(|file| file.path.as_path())
}

fn current(state: &AppState, layout: &Layout) -> Result<Current, String> {
    settle(state);
    let history = state
        .history()
        .ok_or_else(|| "the history is not running".to_owned())?;
    let queue = protected_path(layout, "session.json")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| session::parse(&text).ok())
        .unwrap_or_default();
    Ok(Current {
        library: current_contents(state)?,
        history: history.all(),
        history_cap: history.max_entries(),
        queue,
        config: state.config(),
    })
}

/// What bringing back each part of `origin` would do now (BK-D7). A plain-thread call.
pub fn restore_plan(
    state: &AppState,
    layout: &Layout,
    data_root: Option<&Path>,
    origin: &Origin,
) -> Result<RestorePlanDto, String> {
    let backup = load(layout, data_root, origin)?;
    Ok(parts::compare(&backup, &current(state, layout)?))
}

/// What a part restore did, when the app did not have to restart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartsReport {
    /// The playlists that came back, by ref.
    pub playlists: Vec<String>,
    /// `(kind, ref)` of each favorite that came back.
    pub favorites: Vec<(String, String)>,
    pub plays: usize,
    /// The problem that stood is over: everything it lost is back.
    pub cleared: bool,
}

/// Brings back the parts `choice` names (BK-D8, BK-D11), on a plain thread:
///
/// 1. The backup is read and checked, and what would replace the queue and settings is
///    worked out. A problem up to here changes nothing.
/// 2. A `restore` set is taken of the data as it is.
/// 3. Playlists, favorites and plays are added while the app runs.
/// 4. The queue, settings and sources are replaced together, and the app restarts through
///    `relaunch`, which only a test's returns from.
pub fn restore_parts_on_thread(
    state: &AppState,
    layout: &Layout,
    data_root: Option<&Path>,
    origin: &Origin,
    choice: &Choice,
    now: SystemTime,
    relaunch: &dyn Relaunch,
) -> Result<PartsReport, String> {
    let backup = load(layout, data_root, origin)?;
    settle(state);
    let replacements = replacements(state, layout, &backup, choice)?;
    let library = state.library()?;
    let history = choice.history.then(|| state.history()).flatten();

    let source: Vec<&str> = match origin {
        Origin::Set(name) => vec![name.as_str()],
        Origin::Earlier(_) => Vec::new(),
    };
    let taken =
        backup::take_set_about(layout, Reason::Restore, None, &source, now).map_err(|error| {
            format!("the backup before the restore failed, so nothing was changed: {error}")
        })?;

    let mut report = PartsReport::default();
    if let (Held::Is(held), true) = (
        &backup.library,
        choice.favorites || !choice.playlists.is_empty(),
    ) {
        let ids = choice.playlists.iter().cloned().collect();
        let brought = parts::bring_back(&library, held.clone(), ids, choice.favorites)
            .map_err(|error| error.to_string())?;
        report.playlists = brought.playlists;
        report.favorites = brought.favorites;
        report.cleared = clear_when_whole(state, layout, &backup, held)?;
    }
    if let (Held::Is(records), Some(history)) = (&backup.history, history) {
        report.plays = history.merge(records.clone())?;
    }
    drop(library);
    tracing::info!(
        ?origin,
        pre_restore_set = %taken.name,
        playlists = report.playlists.len(),
        favorites = report.favorites.len(),
        plays = report.plays,
        replaced = replacements.len(),
        "parts of a backup were brought back"
    );
    if !replacements.is_empty() {
        state.set_restoring(true);
        if let Err(error) = restore::replace_files(&replacements, now) {
            state.set_restoring(false);
            return Err(error.to_string());
        }
        relaunch.relaunch();
        state.set_restoring(false);
    }
    Ok(report)
}

/// The files the ticked single parts replace, with their new text.
fn replacements(
    state: &AppState,
    layout: &Layout,
    backup: &Backup,
    choice: &Choice,
) -> Result<Vec<(std::path::PathBuf, Vec<u8>)>, String> {
    let missing = || "this backup does not have what was asked for".to_owned();
    let target = |name: &str| {
        protected_path(layout, name)
            .map(Path::to_path_buf)
            .ok_or_else(missing)
    };
    let mut files = Vec::new();
    if choice.queue {
        let Held::Is(queue) = &backup.queue else {
            return Err(missing());
        };
        files.push((
            target("session.json")?,
            session::encode(queue)?.into_bytes(),
        ));
        if let Some(parked) = &backup.parked {
            files.push((
                target("session.parked.json")?,
                session::encode(parked)?.into_bytes(),
            ));
        }
    }
    if choice.settings || choice.sources {
        let Held::Is(text) = &backup.config else {
            return Err(missing());
        };
        let config = parts::chosen_config(&state.config(), text, choice, backup.whole)?;
        files.push((target("config.toml")?, config.to_toml()?.into_bytes()));
    }
    Ok(files)
}

/// Clears the degraded marker once everything a set from before it held is back (BK-D17).
/// Bringing back a part of it leaves the problem, and the older sets' protection, standing.
fn clear_when_whole(
    state: &AppState,
    layout: &Layout,
    backup: &Backup,
    held: &Contents,
) -> Result<bool, String> {
    let protection = retention_protection(layout);
    let before = backup
        .created_at
        .as_deref()
        .and_then(backup::parse_rfc3339)
        .is_some_and(|created| protection.clears_on_restore(created));
    let whole = current_contents(state)?.is_some_and(|now| parts::holds_all(&now, held));
    if protection == Protection::Absent || !before || !whole {
        return Ok(false);
    }
    clear_marker(layout);
    state.dismiss_library_notice();
    Ok(true)
}
/// Accepts the empty start after a damaged or newer `library.db` (V2-D31): the
/// marker goes. A plain-thread call.
pub fn dismiss(layout: &Layout) -> Result<(), String> {
    dismiss_warning(layout).map_err(|error| error.to_string())
}

/// The backup set taken before forgetting missing tracks with their dangling
/// favorites (V2-D31). A plain-thread call; when it fails, nothing is forgotten.
pub fn forget_missing_set() -> Result<String, String> {
    let layout = super::app_layout().ok_or_else(|| "no data folder is available".to_owned())?;
    take_set_at(&layout, Reason::ForgetMissing, SystemTime::now())
}

/// The backup set taken before a source's data is deleted (V2-D38). A plain-thread
/// call; when it fails, nothing is deleted.
pub fn source_removal_set() -> Result<String, String> {
    let layout = super::app_layout().ok_or_else(|| "no data folder is available".to_owned())?;
    take_set_at(&layout, Reason::SourceRemove, SystemTime::now())
}

/// Takes a set of `reason` and returns its name. The change it precedes must not
/// happen when this fails.
pub(crate) fn take_set_at(
    layout: &Layout,
    reason: Reason,
    now: SystemTime,
) -> Result<String, String> {
    backup::take_set(layout, reason, now)
        .map(|set| set.name)
        .map_err(not_taken)
}

/// The set taken before a playlist is deleted, which names it (BK-D10). When it fails,
/// nothing is deleted.
pub(crate) fn take_delete_set(
    layout: &Layout,
    subject: Subject,
    now: SystemTime,
) -> Result<String, String> {
    backup::take_set_about(layout, Reason::PlaylistDelete, Some(subject), &[], now)
        .map(|set| set.name)
        .map_err(not_taken)
}

fn not_taken(error: Error) -> String {
    format!("the backup before the change failed, so nothing was changed: {error}")
}

/// Restores a whole backup set and restarts the app (V2-D31, BK-D9). It runs on a plain
/// thread:
///
/// 1. The open library leaves `AppState` (the status is `NotReady`). No other `Arc`
///    to it may remain, because a read in flight holds one; the wait for that is
///    bounded by `wait`. If one remains, the library goes back in place and the
///    restore is refused with nothing changed.
/// 2. The library is dropped, which closes its files. Then `restore::restore` moves
///    the live files aside and copies the set in, after its own pre-restore set.
/// 3. The app restarts through `relaunch`. A failure reopens the library through the
///    normal open path and returns the error. A `relaunch` that returns (only a test's
///    does) is followed by the same reopen, so the app keeps working.
pub fn restore_on_thread(
    state: &AppState,
    layout: &Layout,
    set: &str,
    now: SystemTime,
    wait: Duration,
    relaunch: &dyn Relaunch,
) -> Result<restore::Report, String> {
    let local = state.sources.local();
    settle(state);
    let library = match state.take_library()? {
        Some(library) => match wait_alone(library, wait) {
            Ok(library) => Some(library),
            Err(shared) => {
                state.set_library(LibraryStatus::Open(shared));
                return Err(
                    "a read of library.db is still running; nothing was restored, try again"
                        .to_owned(),
                );
            }
        },
        None => None,
    };
    // Closed before any file moves: the writer's close checkpoints the WAL.
    drop(library);
    state.set_restoring(true);
    match restore::restore(layout, set, now) {
        Ok(report) => {
            tracing::info!(
                set = %report.set,
                pre_restore_set = ?report.pre_restore_set,
                restored = ?report.restored,
                replaced = ?report.replaced,
                "library.db was restored from a backup set; the app restarts"
            );
            relaunch.relaunch();
            state.set_restoring(false);
            publish_open(state, local.as_deref(), open(layout, SystemTime::now()));
            Ok(report)
        }
        Err(error) => {
            state.set_restoring(false);
            let reopened = open(layout, SystemTime::now());
            let reopen_error = reopened.as_ref().err().map(ToString::to_string);
            publish_open(state, local.as_deref(), reopened);
            Err(match reopen_error {
                None => format!("the restore did not happen: {error}"),
                Some(reopen) => format!(
                    "the restore did not happen: {error}; library.db could not be reopened either: {reopen}"
                ),
            })
        }
    }
}

/// The library once no other `Arc` to it remains, or the library back when `limit`
/// runs out first.
fn wait_alone(library: Arc<Library>, limit: Duration) -> Result<Library, Arc<Library>> {
    let deadline = Instant::now() + limit;
    let mut shared = library;
    loop {
        match Arc::try_unwrap(shared) {
            Ok(library) => return Ok(library),
            Err(still_shared) => {
                if Instant::now() >= deadline {
                    return Err(still_shared);
                }
                shared = still_shared;
                thread::sleep(WAIT_STEP);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use oxitide_core::{Capabilities, SourceActivity, SourceKey, SourceKind};

    use super::super::backup::Reason;
    use super::super::refuse_on_async_runtime;
    use super::super::testing::{
        add_favorite, day, favorites_in, library_with_playlist, replace_library_with_a_newer_file,
        Scratch,
    };
    use super::*;

    /// Records each restart, and returns from it like a test must.
    #[derive(Default)]
    struct Recording(AtomicUsize);

    impl Relaunch for Recording {
        fn relaunch(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Recording {
        fn restarts(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn info(key: &str, state: SourceState) -> SourceInfo {
        SourceInfo {
            key: SourceKey::new(key).unwrap(),
            kind: if key == TIDAL_KEY {
                SourceKind::Tidal
            } else {
                SourceKind::Local
            },
            name: key.into(),
            state,
            message: None,
            activity: SourceActivity::None,
            caps: Capabilities::none(),
        }
    }

    /// A library with favorites A and B and the state files a set copies, and one
    /// daily set of it. Returns the set's name.
    fn library_and_set(scratch: &Scratch, layout: &Layout) -> String {
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v1\"\n").expect("config");
        std::fs::write(scratch.config().join("session.json"), "{\"queue\":[1]}").expect("session");
        {
            let library = open(layout, day(0)).expect("open");
            add_favorite(&library, "local:aaaa");
            add_favorite(&library, "local:bbbb");
        }
        backup::take_set(layout, Reason::Daily, day(0))
            .expect("the set")
            .name
    }

    /// A state with `library` open in it, as the startup open leaves it.
    fn state_with(library: Library) -> AppState {
        let state = AppState::default();
        state.set_library(LibraryStatus::Open(Arc::new(library)));
        state
    }

    fn open_favorites(state: &AppState) -> Vec<String> {
        let library = state.library().expect("the library is open");
        let path = library.path().to_path_buf();
        drop(library);
        favorites_in(&path)
    }

    #[test]
    fn the_notices_follow_the_library_local_and_tidal() {
        let scratch = Scratch::new("admin-notices");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        replace_library_with_a_newer_file(&layout);
        let state = state_with(open(&layout, day(1)).expect("the newer start"));
        assert!(
            matches!(notices(&state).library, Some(LibraryNotice::Newer { .. })),
            "a newer file is a warning"
        );
        state.dismiss_library_notice();
        assert_eq!(
            notices(&state).library,
            None,
            "the dismissal hides it for the session"
        );

        let failed = AppState::default();
        failed.set_library(LibraryStatus::Failed("no disk".into()));
        assert_eq!(
            notices(&failed).library,
            Some(LibraryNotice::Failed {
                message: "no disk".into()
            })
        );
        let opening = AppState::default();
        assert_eq!(
            notices(&opening).library,
            None,
            "still opening: nothing yet"
        );
        assert_eq!(notices(&opening).local_db, None);
    }

    #[test]
    fn a_rebuilt_local_db_and_a_signed_out_tidal_have_their_notices() {
        assert_eq!(
            local_db_notice(Some(OpenStatus::RebuiltCorrupt {
                reason: "not a database".into(),
                renamed_to: PathBuf::from("local.db.corrupt"),
            })),
            Some(LocalDbNotice::RebuiltCorrupt {
                reason: "not a database".into()
            })
        );
        assert_eq!(local_db_notice(Some(OpenStatus::Ready)), None);
        assert_eq!(local_db_notice(None), None);

        let signed_out_with_local = [
            info(TIDAL_KEY, SourceState::SignedOut),
            info("local", SourceState::Ready),
        ];
        assert!(tidal_signed_out(&signed_out_with_local));
        let alone = [
            info(TIDAL_KEY, SourceState::SignedOut),
            info("local", SourceState::Disabled),
        ];
        assert!(
            !tidal_signed_out(&alone),
            "TIDAL alone shows the login, not the notice"
        );
        let signed_in = [
            info(TIDAL_KEY, SourceState::Ready),
            info("local", SourceState::NeedsSetup),
        ];
        assert!(!tidal_signed_out(&signed_in));
    }

    #[test]
    fn backup_sets_list_newest_first_and_mark_an_unreadable_set_without_hiding_it() {
        let scratch = Scratch::new("admin-sets");
        let layout = scratch.layout();
        drop(open(&layout, day(0)).expect("open"));
        let older = backup::take_set(&layout, Reason::Daily, day(0)).expect("older");
        let newer = backup::take_set(&layout, Reason::ForgetMissing, day(1)).expect("newer");
        std::fs::write(newer.path.join("library.db"), b"not a database").expect("damage");

        let sets = backups(&layout).sets;
        assert_eq!(
            sets.iter().map(|set| set.name.as_str()).collect::<Vec<_>>(),
            [newer.name.as_str(), older.name.as_str()],
            "newest first"
        );
        assert!(!sets[0].readable, "the damaged set is marked");
        assert!(sets[0].problem.is_some());
        assert_eq!(sets[0].reason.as_deref(), Some("forget-missing"));
        assert!(sets[1].readable);
        assert_eq!(sets[1].problem, None);
        assert_eq!(sets[1].reason.as_deref(), Some("daily"));
        assert_eq!(
            sets[1].app_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );

        assert_eq!(
            sets[1].counts,
            Some(Counts {
                favorites: 0,
                playlists: 0,
                playlist_entries: 0
            })
        );
        assert!(sets[1]
            .created_at
            .as_deref()
            .is_some_and(|at| at.ends_with('Z')));
    }

    #[test]
    fn a_restore_with_a_read_still_holding_the_library_is_refused_and_the_library_stays() {
        let scratch = Scratch::new("admin-held");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        let library = Arc::new(open(&layout, day(1)).expect("open"));
        let held = Arc::clone(&library);
        let state = AppState::default();
        state.set_library(LibraryStatus::Open(library));
        let relaunch = Recording::default();

        let error = restore_on_thread(
            &state,
            &layout,
            &set,
            day(2),
            Duration::from_millis(60),
            &relaunch,
        )
        .expect_err("refused while a read holds the library");
        assert!(error.contains("still running"), "{error}");
        assert_eq!(relaunch.restarts(), 0);
        assert!(state.library().is_ok(), "the library is back in place");
        drop(held);
        assert!(state.library().is_ok());
    }

    #[test]
    fn a_restore_copies_the_set_back_restarts_and_keeps_the_library_usable() {
        let scratch = Scratch::new("admin-restore");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        let state = state_with(open(&layout, day(1)).expect("open"));
        {
            let library = state.library().expect("open");
            add_favorite(&library, "local:cccc");
        }
        std::fs::write(scratch.config().join("config.toml"), "theme = \"v2\"\n").expect("edit");
        let relaunch = Recording::default();

        let report = restore_on_thread(
            &state,
            &layout,
            &set,
            day(2),
            Duration::from_secs(5),
            &relaunch,
        )
        .expect("restored");
        assert_eq!(report.set, set);
        assert!(report.pre_restore_set.is_some(), "a restore set came first");
        assert_eq!(relaunch.restarts(), 1, "the restart seam was called once");
        assert_eq!(
            std::fs::read_to_string(scratch.config().join("config.toml")).expect("config"),
            "theme = \"v1\"\n",
            "the state file is the set's"
        );
        assert_eq!(
            open_favorites(&state),
            ["local:aaaa", "local:bbbb"],
            "the library is the set's, and it is open again"
        );
        assert!(!state.restoring(), "the exit flushes are allowed again");
    }

    #[test]
    fn a_refused_restore_leaves_the_files_and_reopens_the_library() {
        let scratch = Scratch::new("admin-refused");
        let layout = scratch.layout();
        let set = library_and_set(&scratch, &layout);
        std::fs::write(scratch.config().join("session.json"), "{\"queue\":[2]}").expect("edit");
        let set_path = backup::list_sets(&layout)
            .into_iter()
            .find(|candidate| candidate.name == set)
            .expect("the set")
            .path;
        std::fs::write(set_path.join("session.json"), "{\"tampered\":1}").expect("tamper");
        let state = state_with(open(&layout, day(1)).expect("open"));
        let relaunch = Recording::default();

        let error = restore_on_thread(
            &state,
            &layout,
            &set,
            day(2),
            Duration::from_secs(5),
            &relaunch,
        )
        .expect_err("refused: the set does not match its manifest");
        assert!(error.starts_with("the restore did not happen"), "{error}");
        assert_eq!(relaunch.restarts(), 0);
        assert_eq!(
            std::fs::read_to_string(scratch.config().join("session.json")).expect("state"),
            "{\"queue\":[2]}",
            "nothing changed"
        );
        assert_eq!(
            open_favorites(&state),
            ["local:aaaa", "local:bbbb"],
            "the library is open again"
        );
    }

    #[test]
    fn dismissing_removes_the_marker_and_the_notice_stays_hidden() {
        let scratch = Scratch::new("admin-dismiss");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        replace_library_with_a_newer_file(&layout);
        drop(open(&layout, day(1)).expect("the newer start writes the marker"));
        assert!(layout.marker().exists());

        dismiss(&layout).expect("dismissed");
        assert!(!layout.marker().exists(), "the marker is gone");
        dismiss(&layout).expect("dismissing again is not an error");
        let next = open(&layout, day(2)).expect("the next start");
        assert!(
            next.warning().is_none(),
            "no marker, no warning on the next start"
        );
    }

    #[test]
    fn a_pre_operation_set_is_listed_under_its_reason_and_restorable_before_the_change() {
        let scratch = Scratch::new("admin-pre-op");
        let layout = scratch.layout();
        drop(library_with_playlist(&layout));
        let name = take_set_at(&layout, Reason::ForgetMissing, day(0)).expect("the set");
        assert!(
            backups(&layout).sets.iter().any(|set| set.name == name
                && set.readable
                && set.reason.as_deref() == Some("forget-missing")),
            "the set is listed, readable and named for its reason"
        );
    }

    #[test]
    fn on_plain_thread_runs_off_the_runtime_and_answers() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let thread = runtime
            .block_on(on_plain_thread(|| {
                std::thread::current().name().map(str::to_owned)
            }))
            .expect("answered");
        assert_eq!(thread.as_deref(), Some("oxitide-library-admin"));
        let plain_is_allowed = runtime
            .block_on(on_plain_thread(|| refuse_on_async_runtime().is_ok()))
            .expect("answered");
        assert!(plain_is_allowed, "the plain thread is not an async runtime");
        let refused_inside_runtime = runtime.block_on(async { refuse_on_async_runtime().is_err() });
        assert!(refused_inside_runtime, "a runtime thread is refused");
    }
}
