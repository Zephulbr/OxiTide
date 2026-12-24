//! Local playback history: a pure listen tracker, a JSONL store with a
//! background writer, and stats derived on read (spec §5.1, §6.3; QoL-D9).
//! No network, no engine changes: it rides the same event feed as scrobbling.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_audio::engine::EngineEvent;
use oxitide_audio::queue::QueueItem;
use oxitide_core::refs::lenient;
use oxitide_core::{AlbumRef, ArtRef, ArtistLink, ArtistRef, TrackRef};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use serde::{Deserialize, Serialize};

/// A play is recorded at 30 s listened, or half the track under a minute.
pub const HISTORY_MIN_MS: u64 = 30_000;
pub const HISTORY_SHORT_TRACK_MS: u64 = 60_000;
/// A play is completed at 90% listened or when the position reached the end.
pub const HISTORY_END_SLACK_MS: u64 = 1_500;
/// Positive position deltas larger than this are seeks, not listening.
pub const SEEK_MAX_MS: u64 = 3_000;
/// Default cap; config `history.max_entries` overrides.
pub const DEFAULT_MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub track_id: TrackRef,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_secs: u32,
    #[serde(default)]
    pub cover: Option<ArtRef>,
    /// Unix seconds (UTC) when playback actually started.
    pub started_at: i64,
    pub listened_ms: u64,
    pub completed: bool,
    /// Name-link ids (see `QueueItem`); absent on records written before them
    /// and on plays whose source carried names only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artist_refs: Vec<ArtistLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<AlbumRef>,
}

/// One recorded play of a local track, for the local mixes (the rules' `Play`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPlay {
    pub track: TrackRef,
    /// Unix seconds (UTC) when playback actually started.
    pub at: i64,
    pub completed: bool,
}

/// The `history.jsonl` line format. 1: ids are `<source>:<id>` refs. Lines
/// without a version predate it and hold bare numbers; both read the same.
const HISTORY_VERSION: u32 = 1;

/// One `history.jsonl` line: a `HistoryRecord` with its ids in the ref form
/// and a version. File-only: the History page receives `HistoryRecord`.
#[derive(Debug, Serialize, Deserialize)]
struct StoredRecord {
    #[serde(default)]
    version: u32,
    track_id: TrackRef,
    title: String,
    artist: String,
    album: String,
    duration_secs: u32,
    #[serde(default, with = "lenient::opt_art")]
    cover: Option<ArtRef>,
    started_at: i64,
    listened_ms: u64,
    completed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    artist_refs: Vec<ArtistLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    album_id: Option<AlbumRef>,
}

impl From<&HistoryRecord> for StoredRecord {
    fn from(record: &HistoryRecord) -> Self {
        Self {
            version: HISTORY_VERSION,
            track_id: record.track_id.clone(),
            title: record.title.clone(),
            artist: record.artist.clone(),
            album: record.album.clone(),
            duration_secs: record.duration_secs,
            cover: record.cover.clone(),
            started_at: record.started_at,
            listened_ms: record.listened_ms,
            completed: record.completed,
            artist_refs: record.artist_refs.clone(),
            album_id: record.album_id.clone(),
        }
    }
}

impl From<StoredRecord> for HistoryRecord {
    fn from(stored: StoredRecord) -> Self {
        Self {
            track_id: stored.track_id,
            title: stored.title,
            artist: stored.artist,
            album: stored.album,
            duration_secs: stored.duration_secs,
            cover: stored.cover,
            started_at: stored.started_at,
            listened_ms: stored.listened_ms,
            completed: stored.completed,
            artist_refs: stored.artist_refs,
            album_id: stored.album_id,
        }
    }
}

fn to_line(record: &HistoryRecord) -> serde_json::Result<String> {
    serde_json::to_string(&StoredRecord::from(record))
}

fn from_line(line: &str) -> Result<HistoryRecord, String> {
    let stored: StoredRecord = serde_json::from_str(line).map_err(|error| error.to_string())?;
    Ok(HistoryRecord::from(stored))
}

/// A whole `history.jsonl` through the line reader, in file order (oldest
/// first). Unlike the store's load, one line that does not read fails the whole
/// file, and nothing is trimmed: the release build's first run (`migrate.rs`)
/// rewrites a file only when every record in it survives. The error names the
/// line number only, never its text (a line holds titles).
pub(crate) fn parse_file(text: &str) -> Result<Vec<HistoryRecord>, String> {
    let mut records = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match from_line(line) {
            Ok(record) => records.push(record),
            Err(_) => return Err(format!("line {} did not read", index + 1)),
        }
    }
    Ok(records)
}

/// A `history.jsonl` in file order (oldest first), as the store loads it: a line that does
/// not read is skipped, so one bad line never loses the rest.
pub(crate) fn parse_lines(text: &str) -> Vec<HistoryRecord> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| match from_line(line) {
            Ok(record) => Some(record),
            Err(e) => {
                tracing::warn!("skipping malformed history line: {e}");
                None
            }
        })
        .collect()
}

/// The records of `other` that `current` lacks (same track, same start), the newest first.
pub(crate) fn missing_from(
    current: &[HistoryRecord],
    other: &[HistoryRecord],
) -> Vec<HistoryRecord> {
    let mut seen: HashSet<(&TrackRef, i64)> = current
        .iter()
        .map(|record| (&record.track_id, record.started_at))
        .collect();
    let mut missing: Vec<HistoryRecord> = other
        .iter()
        .filter(|record| seen.insert((&record.track_id, record.started_at)))
        .cloned()
        .collect();
    missing.sort_by_key(|record| std::cmp::Reverse(record.started_at));
    missing
}

/// The text a rewrite writes for `records` in file order: one line each.
pub(crate) fn encode_file(records: &[HistoryRecord]) -> Result<String, String> {
    let mut text = String::new();
    for record in records {
        text.push_str(&to_line(record).map_err(|error| error.to_string())?);
        text.push('\n');
    }
    Ok(text)
}

/// The play currently accumulating, if playback has started.
#[derive(Debug)]
struct ActivePlay {
    item: QueueItem,
    started_at: i64,
    last_pos_ms: u64,
    duration_ms: u64,
    listened_ms: u64,
}

/// Pure listen state machine: finalizes a play on track transition, queue
/// end, or an explicit `finish` (exit/logout). Paused restores never start.
#[derive(Debug, Default)]
pub struct HistoryTracker {
    current: Option<ActivePlay>,
    pending_start: Option<QueueItem>,
    /// The engine's crossfade length: a crossfading track hands over this long
    /// before its end, which still counts as played to the end.
    crossfade_ms: u64,
}

impl HistoryTracker {
    /// Feed one engine event; returns a record when a play just finalized.
    pub fn on_event(&mut self, event: &EngineEvent, now: i64) -> Option<HistoryRecord> {
        match event {
            EngineEvent::NowPlaying(Some(item)) => {
                let finalized = self.finalize();
                self.pending_start = Some(item.clone());
                finalized
            }
            EngineEvent::NowPlaying(None) => {
                let finalized = self.finalize();
                self.pending_start = None;
                finalized
            }
            EngineEvent::State(state) => {
                self.crossfade_ms = state.crossfade_ms as u64;
                if state.playing {
                    if let Some(item) = self.pending_start.take() {
                        self.start(item, now);
                    } else if self.current.is_none() {
                        // A replay after a queue end (or a stop) has no fresh
                        // NowPlaying: the engine carries the item on the state.
                        if let Some(item) = state.current.clone() {
                            self.start(item, now);
                        }
                    }
                }
                None
            }
            EngineEvent::Position {
                position_ms,
                duration_ms,
                ..
            } => {
                if let Some(play) = self.current.as_mut() {
                    let delta = position_ms.saturating_sub(play.last_pos_ms);
                    if delta > 0 && delta <= SEEK_MAX_MS {
                        play.listened_ms += delta;
                    }
                    play.last_pos_ms = *position_ms;
                    if *duration_ms > 0 {
                        play.duration_ms = *duration_ms;
                    }
                }
                None
            }
            EngineEvent::Beat(_) | EngineEvent::Error { .. } => None,
        }
    }

    /// The current play as a record for the first history page.
    pub fn in_flight(&self) -> Option<HistoryRecord> {
        let play = self.current.as_ref()?;
        Some(record_from(
            &play.item,
            play.started_at,
            play.listened_ms,
            false,
        ))
    }

    /// Finalize the current play (exit / logout). No-op without one.
    pub fn finish(&mut self) -> Option<HistoryRecord> {
        self.finalize()
    }

    /// Drop the in-flight and pending play without recording it (history
    /// cleared, or recording turned off mid-play).
    fn reset(&mut self) {
        self.current = None;
        self.pending_start = None;
    }

    fn start(&mut self, item: QueueItem, now: i64) {
        self.current = Some(ActivePlay {
            item,
            started_at: now,
            last_pos_ms: 0,
            duration_ms: 0,
            listened_ms: 0,
        });
    }

    fn finalize(&mut self) -> Option<HistoryRecord> {
        let play = self.current.take()?;
        let duration_ms = if play.duration_ms > 0 {
            play.duration_ms
        } else {
            play.item.duration_secs as u64 * 1000
        };
        if !should_record(play.listened_ms, duration_ms) {
            return None;
        }
        let completed = is_completed(
            play.listened_ms,
            duration_ms,
            play.last_pos_ms,
            self.crossfade_ms,
        );
        Some(record_from(
            &play.item,
            play.started_at,
            play.listened_ms,
            completed,
        ))
    }
}

/// Recorded at 30 s listened, or half the track under a minute (QoL-D9).
fn should_record(listened_ms: u64, duration_ms: u64) -> bool {
    if listened_ms >= HISTORY_MIN_MS {
        return true;
    }
    duration_ms > 0 && duration_ms < HISTORY_SHORT_TRACK_MS && listened_ms * 2 >= duration_ms
}

/// Completed at 90% listened or a position within one tick (plus any
/// crossfade hand-over) of the end.
fn is_completed(listened_ms: u64, duration_ms: u64, last_pos_ms: u64, crossfade_ms: u64) -> bool {
    if duration_ms == 0 {
        return false;
    }
    listened_ms * 10 >= duration_ms * 9
        || last_pos_ms.saturating_add(HISTORY_END_SLACK_MS + crossfade_ms) >= duration_ms
}

fn record_from(
    item: &QueueItem,
    started_at: i64,
    listened_ms: u64,
    completed: bool,
) -> HistoryRecord {
    HistoryRecord {
        track_id: item.track_id.clone(),
        title: item.title.clone(),
        artist: item.artist.clone(),
        album: item.album.clone(),
        duration_secs: item.duration_secs,
        cover: item.cover.clone(),
        started_at,
        listened_ms,
        completed,
        artist_refs: item.artist_refs.clone(),
        album_id: item.album_id.clone(),
    }
}

/// Unix seconds (UTC).
/// The first name of a display string ("A, B").
fn first_of(artists: &str) -> String {
    artists.split(", ").next().unwrap_or_default().to_owned()
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `<config dir>/history.jsonl`, beside `config.toml`.
pub fn history_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("history.jsonl"))
}

enum WriterMsg {
    Append(HistoryRecord),
    /// Add the plays the log lacks (a backup's, BK-D8); answers how many were added.
    Merge(Vec<HistoryRecord>, Sender<Result<usize, String>>),
    Clear,
    Flush(Sender<()>),
}

/// The history log and its tracker. `record` is cheap (in-memory only); a
/// dedicated thread owns every file write, so the engine event path never
/// blocks on disk.
pub struct HistoryStore {
    tracker: Mutex<HistoryTracker>,
    records: Arc<Mutex<VecDeque<HistoryRecord>>>, // newest first
    tx: Sender<WriterMsg>,
    enabled: AtomicBool,
    max_entries: Arc<AtomicUsize>,
    /// Told when a play of a **local** track finished and when the log was cleared (the
    /// local mixes recompute on it, M6 T44). Set once; called on whatever thread
    /// finalized the play, so it must only note and return.
    on_local_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl HistoryStore {
    pub fn start(path: PathBuf, max_entries: usize, enabled: bool) -> Self {
        let max_entries = Arc::new(AtomicUsize::new(max_entries.max(1)));
        // The log is read by the writer thread, off the start-up path (Track
        // 13); every read goes through `flush`, which the writer answers only
        // after loading, so no page or stats call sees a half-loaded log.
        let records = Arc::new(Mutex::new(VecDeque::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        let writer_records = records.clone();
        let writer_max = max_entries.clone();
        thread::Builder::new()
            .name("oxitide-history".into())
            .spawn(move || writer_main(path, writer_records, writer_max, rx))
            .expect("spawn history writer");
        Self {
            tracker: Mutex::new(HistoryTracker::default()),
            records,
            tx,
            enabled: AtomicBool::new(enabled),
            max_entries,
            on_local_change: OnceLock::new(),
        }
    }

    /// Registers the one observer of local plays (see the field). A second call is
    /// ignored.
    pub fn set_observer(&self, observer: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_local_change.set(Box::new(observer));
    }

    fn plays_changed(&self) {
        if let Some(observer) = self.on_local_change.get() {
            observer();
        }
    }

    /// Queues a finalized play for the writer and tells the observer. A play of any source
    /// counts: the local mixes match a streamed song to the library's own copy of it.
    fn append(&self, record: HistoryRecord) {
        let _ = self.tx.send(WriterMsg::Append(record));
        self.plays_changed();
    }

    /// Every recorded play of a local track (the in-flight play excluded, as for stats),
    /// as the mixes' rules want them. Other sources' records are left out here.
    pub fn local_plays(&self) -> Vec<LocalPlay> {
        self.flush();
        let records = self.records.lock().unwrap();
        records
            .iter()
            .filter(|record| record.track_id.is_source(LOCAL_SOURCE_KEY))
            .map(|record| LocalPlay {
                track: record.track_id.clone(),
                at: record.started_at,
                completed: record.completed,
            })
            .collect()
    }

    /// Every recorded play of another source's track, by title and first artist, for the
    /// mixes' matching (`mixes::rules::matched_plays`). Nothing leaves the process.
    pub fn other_plays(&self) -> Vec<crate::mixes::rules::OtherPlay> {
        self.flush();
        let records = self.records.lock().unwrap();
        records
            .iter()
            .filter(|record| !record.track_id.is_source(LOCAL_SOURCE_KEY))
            .map(|record| crate::mixes::rules::OtherPlay {
                title: record.title.clone(),
                artist: record
                    .artist_refs
                    .first()
                    .map(|link| link.name.clone())
                    // Older records carry the names only, joined for one line.
                    .unwrap_or_else(|| first_of(&record.artist)),
                at: record.started_at,
                completed: record.completed,
            })
            .collect()
    }

    /// Toggling off also drops the in-flight play so it neither shows in the
    /// page nor finalizes later; re-enabling resumes on the next engine event
    /// that carries the playing track.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
        if !enabled {
            self.tracker.lock().unwrap().reset();
        }
    }

    pub fn set_max_entries(&self, max_entries: usize) {
        self.max_entries.store(max_entries.max(1), Ordering::SeqCst);
    }

    /// Feed one engine event. In-memory only; the writer thread persists any
    /// finalized record.
    pub fn record(&self, event: &EngineEvent) {
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        let finalized = {
            let mut tracker = self.tracker.lock().unwrap();
            tracker.on_event(event, now_epoch())
        };
        if let Some(record) = finalized {
            self.append(record);
        }
    }

    /// Finalize the in-flight play and wait for the writer to drain (exit and
    /// logout). Best effort: never blocks longer than two seconds.
    pub fn finalize_now(&self) {
        let finalized = {
            let mut tracker = self.tracker.lock().unwrap();
            tracker.finish()
        };
        if let Some(record) = finalized {
            self.append(record);
        }
        self.flush();
    }

    /// Wait for the writer to process every queued append. Reads go through
    /// this so a page never races a just-finalized play.
    fn flush(&self) {
        let (ack_tx, ack_rx) = std::sync::mpsc::channel();
        if self.tx.send(WriterMsg::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }

    /// Every recorded play, newest first (the in-flight play excluded).
    pub fn all(&self) -> Vec<HistoryRecord> {
        self.flush();
        self.records.lock().unwrap().iter().cloned().collect()
    }

    /// The most plays the log keeps.
    pub fn max_entries(&self) -> usize {
        self.max_entries.load(Ordering::SeqCst).max(1)
    }

    /// Adds the plays of `records` the log lacks, each at its place in time, and returns how
    /// many (BK-D8). Nothing already in the log is removed: a full log takes none, and one
    /// that is nearly full takes the newest.
    pub fn merge(&self, records: Vec<HistoryRecord>) -> Result<usize, String> {
        let (ack, answer) = std::sync::mpsc::channel();
        self.tx
            .send(WriterMsg::Merge(records, ack))
            .map_err(|_| "the history is not running".to_string())?;
        let added = answer
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "the history did not answer".to_string())??;
        if added > 0 {
            self.plays_changed();
        }
        Ok(added)
    }

    /// Newest-first page; the in-flight play is prepended (spec §6.3) and is
    /// included in `total`.
    pub fn page(&self, offset: usize, limit: usize) -> (Vec<HistoryRecord>, usize) {
        self.flush();
        let inflight = self.tracker.lock().unwrap().in_flight();
        let records = self.records.lock().unwrap();
        let total = records.len() + usize::from(inflight.is_some());
        let items = inflight
            .into_iter()
            .chain(records.iter().cloned())
            .skip(offset)
            .take(limit)
            .collect();
        (items, total)
    }

    /// Derived on read; the in-flight play is deliberately excluded (spec §6.3).
    pub fn stats(&self, offset_minutes: i32) -> Stats {
        self.flush();
        let records = self.records.lock().unwrap();
        compute_stats(&records, now_epoch(), offset_minutes)
    }

    /// An artist's most played tracks, most plays first, at most `limit` (the Artists
    /// page's panel): the plays whose credits name `artist`. The in-flight play is
    /// left out, as for stats; a record without ids (older plays, names only) never
    /// counts.
    pub fn artist_top_tracks(&self, artist: &ArtistRef, limit: usize) -> Vec<TopTrack> {
        self.flush();
        let records = self.records.lock().unwrap();
        artist_top_tracks(&records, artist, limit)
    }

    /// Recorded plays per requested track ref (the in-flight play excluded, as
    /// for stats). Every requested ref is present; unplayed refs count 0.
    pub fn play_counts(&self, ids: &[TrackRef]) -> HashMap<TrackRef, u32> {
        self.flush();
        let records = self.records.lock().unwrap();
        count_plays(&records, ids)
    }

    /// Empty the log and remove the file, including the in-flight play.
    pub fn clear(&self) {
        self.tracker.lock().unwrap().reset();
        if self.tx.send(WriterMsg::Clear).is_ok() {
            self.flush();
        }
        self.plays_changed();
    }
}

fn artist_top_tracks(
    records: &VecDeque<HistoryRecord>,
    artist: &ArtistRef,
    limit: usize,
) -> Vec<TopTrack> {
    let mut tracks = HashMap::new();
    for record in records {
        if record.artist_refs.iter().any(|link| &link.artist == artist) {
            tally_track(&mut tracks, record);
        }
    }
    ranked_tracks(tracks, limit)
}

/// Counts one play into its track's tally; the newest play names the track.
fn tally_track(tracks: &mut HashMap<TrackRef, (TopTrack, i64)>, record: &HistoryRecord) {
    let (track, newest) = tracks.entry(record.track_id.clone()).or_insert_with(|| {
        let track = TopTrack {
            track_id: record.track_id.clone(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            cover: None,
            plays: 0,
            listened_ms: 0,
        };
        (track, i64::MIN)
    });
    track.plays += 1;
    track.listened_ms += record.listened_ms;
    if record.started_at >= *newest {
        *newest = record.started_at;
        track.title = record.title.clone();
        track.artist = record.artist.clone();
        track.album = record.album.clone();
        if record.cover.is_some() {
            track.cover = record.cover.clone();
        }
    }
}

/// The tallied tracks, most plays first (ties by title), at most `limit`.
fn ranked_tracks(tracks: HashMap<TrackRef, (TopTrack, i64)>, limit: usize) -> Vec<TopTrack> {
    let mut ranked: Vec<TopTrack> = tracks.into_values().map(|(track, _)| track).collect();
    ranked.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.title.cmp(&b.title)));
    ranked.truncate(limit);
    ranked
}

fn count_plays(records: &VecDeque<HistoryRecord>, ids: &[TrackRef]) -> HashMap<TrackRef, u32> {
    let mut counts: HashMap<TrackRef, u32> = ids.iter().map(|id| (id.clone(), 0)).collect();
    for record in records {
        if let Some(count) = counts.get_mut(&record.track_id) {
            *count += 1;
        }
    }
    counts
}

/// Read the log into memory (newest first); malformed lines are skipped so one
/// bad line never loses the rest. Returns whether the cap trimmed the file.
fn load_records(path: &Path, max_entries: usize) -> (VecDeque<HistoryRecord>, bool) {
    let Ok(text) = fs::read_to_string(path) else {
        return (VecDeque::new(), false);
    };
    let mut records: VecDeque<HistoryRecord> = parse_lines(&text).into_iter().rev().collect();
    let mut trimmed = false;
    while records.len() > max_entries.max(1) {
        records.pop_back();
        trimmed = true;
    }
    (records, trimmed)
}

fn writer_main(
    path: PathBuf,
    records: Arc<Mutex<VecDeque<HistoryRecord>>>,
    max_entries: Arc<AtomicUsize>,
    rx: Receiver<WriterMsg>,
) {
    let (loaded, trimmed) = load_records(&path, max_entries.load(Ordering::SeqCst));
    *records.lock().unwrap() = loaded;
    if trimmed {
        let snapshot = records.lock().unwrap().clone();
        let _ = rewrite(&path, &snapshot);
    }
    loop {
        match rx.recv() {
            Ok(WriterMsg::Append(record)) => {
                let max = max_entries.load(Ordering::SeqCst).max(1);
                let (line, snapshot) = {
                    let mut records = records.lock().unwrap();
                    records.push_front(record);
                    let mut trimmed = false;
                    while records.len() > max {
                        records.pop_back();
                        trimmed = true;
                    }
                    let line = to_line(records.front().unwrap()).unwrap_or_default();
                    (line, if trimmed { Some(records.clone()) } else { None })
                };
                if !line.is_empty() {
                    if let Err(e) = append_line(&path, &line) {
                        tracing::warn!("history append failed: {e}");
                    }
                }
                if let Some(snapshot) = snapshot {
                    // A cap trim rewrites the whole file; measured ~82 ms in a
                    // debug build at the 10k cap (2 MB), so the §9 rotation
                    // fallback is not needed.
                    let _ = rewrite(&path, &snapshot);
                }
            }
            Ok(WriterMsg::Merge(other, ack)) => {
                let max = max_entries.load(Ordering::SeqCst).max(1);
                let _ = ack.send(merge_records(&path, &records, &other, max));
            }
            Ok(WriterMsg::Clear) => {
                records.lock().unwrap().clear();
                match fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        tracing::warn!("history clear failed: {e}");
                    }
                    _ => {}
                }
            }
            Ok(WriterMsg::Flush(ack)) => {
                let _ = ack.send(());
            }
            Err(_) => break,
        }
    }
}

/// Writes the merged log first and shows it only then, so a failed write changes nothing.
fn merge_records(
    path: &Path,
    records: &Mutex<VecDeque<HistoryRecord>>,
    other: &[HistoryRecord],
    max: usize,
) -> Result<usize, String> {
    let current: Vec<HistoryRecord> = records.lock().unwrap().iter().cloned().collect();
    let mut added = missing_from(&current, other);
    added.truncate(max.saturating_sub(current.len()));
    if added.is_empty() {
        return Ok(0);
    }
    let count = added.len();
    let mut merged = current;
    merged.append(&mut added);
    merged.sort_by_key(|record| std::cmp::Reverse(record.started_at));
    let merged = VecDeque::from(merged);
    rewrite(path, &merged).map_err(|error| format!("the history could not be written: {error}"))?;
    *records.lock().unwrap() = merged;
    Ok(count)
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    file.write_all(b"\n")?;
    file.flush()
}

/// Atomic rewrite (temp file + rename), oldest first. A failure is logged here too.
fn rewrite(path: &Path, records: &VecDeque<HistoryRecord>) -> std::io::Result<()> {
    let mut text = String::new();
    for record in records.iter().rev() {
        if let Ok(line) = to_line(record) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("jsonl.tmp");
    fs::write(&tmp, text)
        .and_then(|_| fs::rename(&tmp, path))
        .inspect_err(|error| {
            tracing::warn!("failed to rewrite history at {}: {error}", path.display());
        })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stats {
    pub total_listened_ms: u64,
    pub listened_ms_7d: u64,
    pub listened_ms_30d: u64,
    pub total_plays: u64,
    pub plays_7d: u64,
    pub plays_30d: u64,
    pub top_artists: Vec<TopEntry>,
    pub top_tracks: Vec<TopTrack>,
    pub top_albums: Vec<TopEntry>,
    pub daily: Vec<DailyEntry>,
    /// All-time plays by local hour of day (24 entries, 0 = midnight).
    pub hourly: Vec<u64>,
    /// All-time plays by local weekday (7 entries, Monday first).
    pub weekdays: Vec<u64>,
    pub distinct_tracks: u64,
    pub distinct_artists: u64,
    pub distinct_albums: u64,
    /// Plays that reached the end (`HistoryRecord::completed`).
    pub completed_plays: u64,
    /// Consecutive local days with a play, ending today (or yesterday, so a
    /// streak is not broken before today's first play).
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopEntry {
    pub name: String,
    pub plays: u64,
    pub listened_ms: u64,
    /// The newest play's track and cover: history keeps names only, so the
    /// UI resolves album/artist ids (and the artist picture) through it.
    pub track_id: TrackRef,
    pub cover: Option<ArtRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopTrack {
    pub track_id: TrackRef,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<ArtRef>,
    pub plays: u64,
    pub listened_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DailyEntry {
    /// Local calendar date (`YYYY-MM-DD`).
    pub date: String,
    pub plays: u64,
    pub listened_ms: u64,
}

const TOP_LIMIT: usize = 10;
const DAILY_DAYS: i64 = 30;

/// Aggregate the log on read. `offset_minutes` is the client's
/// `Date.getTimezoneOffset()` so the daily chart buckets by local day.
pub fn compute_stats(records: &VecDeque<HistoryRecord>, now: i64, offset_minutes: i32) -> Stats {
    let mut stats = Stats::default();
    let week_cutoff = now - 7 * 86_400;
    let month_cutoff = now - 30 * 86_400;
    let shift = offset_minutes as i64 * 60;
    let today = (now - shift).div_euclid(86_400);

    let mut artists: HashMap<String, Tally> = HashMap::new();
    let mut albums: HashMap<String, Tally> = HashMap::new();
    let mut tracks: HashMap<TrackRef, (TopTrack, i64)> = HashMap::new();
    let mut active_days: HashSet<i64> = HashSet::new();
    stats.hourly = vec![0; 24];
    stats.weekdays = vec![0; 7];

    for record in records {
        let local = record.started_at - shift;
        let day = local.div_euclid(86_400);
        active_days.insert(day);
        stats.hourly[(local.rem_euclid(86_400) / 3600) as usize] += 1;
        // 1970-01-01 was a Thursday (index 3 with Monday first).
        stats.weekdays[(day + 3).rem_euclid(7) as usize] += 1;
        if record.completed {
            stats.completed_plays += 1;
        }
        stats.total_listened_ms += record.listened_ms;
        stats.total_plays += 1;
        if record.started_at >= week_cutoff {
            stats.listened_ms_7d += record.listened_ms;
            stats.plays_7d += 1;
        }
        if record.started_at >= month_cutoff {
            stats.listened_ms_30d += record.listened_ms;
            stats.plays_30d += 1;
        }
        if !record.artist.is_empty() {
            artists
                .entry(record.artist.clone())
                .or_insert_with(|| Tally::new(record))
                .add(record);
        }
        if !record.album.is_empty() {
            albums
                .entry(record.album.clone())
                .or_insert_with(|| Tally::new(record))
                .add(record);
        }
        tally_track(&mut tracks, record);
    }

    stats.distinct_tracks = tracks.len() as u64;
    stats.distinct_artists = artists.len() as u64;
    stats.distinct_albums = albums.len() as u64;
    stats.top_artists = top_entries(artists);
    stats.top_albums = top_entries(albums);
    stats.top_tracks = ranked_tracks(tracks, TOP_LIMIT);
    (stats.current_streak_days, stats.longest_streak_days) = streaks(&active_days, today);

    stats.daily = (0..DAILY_DAYS)
        .map(|i| {
            let day = today - (DAILY_DAYS - 1) + i;
            DailyEntry {
                date: date_from_day(day),
                plays: 0,
                listened_ms: 0,
            }
        })
        .collect();
    for record in records {
        let day = (record.started_at - shift).div_euclid(86_400);
        if day >= today - (DAILY_DAYS - 1) && day <= today {
            let index = (day - (today - (DAILY_DAYS - 1))) as usize;
            stats.daily[index].plays += 1;
            stats.daily[index].listened_ms += record.listened_ms;
        }
    }
    stats
}

/// Per-name accumulator for the artist/album top lists. A tally is created
/// from its first record, so the track shown for it always exists.
#[derive(Default)]
struct Tally {
    plays: u64,
    listened_ms: u64,
    newest: Option<i64>,
    track_id: Option<TrackRef>,
    cover: Option<ArtRef>,
}

impl Tally {
    fn new(record: &HistoryRecord) -> Self {
        Self {
            track_id: Some(record.track_id.clone()),
            ..Self::default()
        }
    }

    fn add(&mut self, record: &HistoryRecord) {
        self.plays += 1;
        self.listened_ms += record.listened_ms;
        if self.newest.is_none_or(|newest| record.started_at >= newest) {
            self.newest = Some(record.started_at);
            self.track_id = Some(record.track_id.clone());
            if record.cover.is_some() {
                self.cover = record.cover.clone();
            }
        }
    }
}

/// (current, longest) runs of consecutive active days. The current run may end
/// yesterday: today without a play yet does not break it.
fn streaks(days: &HashSet<i64>, today: i64) -> (u32, u32) {
    let mut longest = 0;
    for &day in days {
        if days.contains(&(day - 1)) {
            continue;
        }
        let mut len = 1;
        while days.contains(&(day + len)) {
            len += 1;
        }
        longest = longest.max(len as u32);
    }
    let end = if days.contains(&today) {
        today
    } else {
        today - 1
    };
    let mut current = 0;
    while days.contains(&(end - current)) {
        current += 1;
    }
    (current as u32, longest)
}

fn top_entries(map: HashMap<String, Tally>) -> Vec<TopEntry> {
    // Every tally starts from a record (`Tally::new`), so it names a track.
    let mut entries: Vec<TopEntry> = map
        .into_iter()
        .filter_map(|(name, tally)| {
            let track_id = tally.track_id?;
            Some(TopEntry {
                name,
                plays: tally.plays,
                listened_ms: tally.listened_ms,
                track_id,
                cover: tally.cover,
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.listened_ms.cmp(&a.listened_ms))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries.truncate(TOP_LIMIT);
    entries
}

/// Days-since-epoch to `YYYY-MM-DD` (Howard Hinnant's civil-from-days).
fn date_from_day(days: i64) -> String {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_audio::engine::PlaybackState;
    use oxitide_audio::output::OutputMode;
    use oxitide_core::ArtistRef;
    use oxitide_tidal::stream::Quality;

    fn item(id: u64, duration_secs: u32) -> QueueItem {
        QueueItem {
            track_id: TrackRef::tidal(id),
            title: format!("T{id}"),
            artist: "A".into(),
            album: "B".into(),
            duration_secs,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    fn playback_state(playing: bool) -> PlaybackState {
        PlaybackState {
            playing,
            buffering: false,
            current: None,
            current_index: None,
            position_ms: 0,
            duration_ms: 0,
            volume: 1.0,
            volume_fixed: false,
            shuffle: false,
            repeat: oxitide_audio::queue::RepeatMode::Off,
            preferred_quality: Quality::Lossless,
            output_mode: OutputMode::Shared,
            bit_perfect: false,
            bit_perfect_notice: None,
            dsp_active: false,
            dsp_stages: Vec::new(),
            crossfade_ms: 0,
            last_transition: None,
            queue: Default::default(),
            queue_rev: 0,
            ended: false,
            stream: None,
            cast: None,
        }
    }

    fn now_playing(item: &QueueItem) -> EngineEvent {
        EngineEvent::NowPlaying(Some(item.clone()))
    }

    fn state(playing: bool) -> EngineEvent {
        EngineEvent::State(playback_state(playing))
    }

    /// A state event that carries the current item, as the engine emits when
    /// playback resumes after a queue end (no fresh NowPlaying).
    fn state_with_current(playing: bool, item: &QueueItem) -> EngineEvent {
        let mut state = playback_state(playing);
        state.current = Some(item.clone());
        EngineEvent::State(state)
    }

    fn position(ms: u64, duration_ms: u64) -> EngineEvent {
        EngineEvent::Position {
            position_ms: ms,
            duration_ms,
            lead_ms: 0,
        }
    }

    /// Start a play and feed `seconds` of 1 s position ticks.
    fn play_seconds(tracker: &mut HistoryTracker, item: &QueueItem, seconds: u64) {
        tracker.on_event(&now_playing(item), 100);
        tracker.on_event(&state(true), 100);
        for step in 1..=seconds {
            tracker.on_event(
                &position(step * 1000, item.duration_secs as u64 * 1000),
                100,
            );
        }
    }

    #[test]
    fn skip_under_thirty_seconds_is_not_recorded() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 20);
        assert_eq!(tracker.on_event(&now_playing(&item(2, 200)), 200), None);
    }

    #[test]
    fn long_play_is_recorded_at_transition() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        let record = tracker
            .on_event(&now_playing(&item(2, 200)), 200)
            .expect("recorded");
        assert_eq!(record.track_id, TrackRef::tidal(1));
        assert_eq!(record.listened_ms, 40_000);
        assert!(!record.completed);
        assert_eq!(record.started_at, 100);
    }

    #[test]
    fn short_track_needs_half_listened() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 45), 20);
        assert_eq!(tracker.on_event(&now_playing(&item(2, 45)), 200), None);

        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 45), 23);
        let record = tracker
            .on_event(&now_playing(&item(2, 45)), 200)
            .expect("recorded");
        assert_eq!(record.listened_ms, 23_000);
    }

    #[test]
    fn queue_end_finalizes() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        let record = tracker
            .on_event(&EngineEvent::NowPlaying(None), 200)
            .expect("recorded");
        assert_eq!(record.track_id, TrackRef::tidal(1));
    }

    #[test]
    fn pause_does_not_finalize() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        assert_eq!(tracker.on_event(&state(false), 200), None);
        for step in 41..=60 {
            tracker.on_event(&position(step * 1000, 200_000), 200);
        }
        let record = tracker
            .on_event(&now_playing(&item(2, 200)), 300)
            .expect("recorded");
        assert_eq!(record.listened_ms, 60_000);
    }

    #[test]
    fn forward_seek_is_not_counted() {
        let mut tracker = HistoryTracker::default();
        tracker.on_event(&now_playing(&item(1, 200)), 100);
        tracker.on_event(&state(true), 100);
        tracker.on_event(&position(30_000, 200_000), 100); // jump: not listened
        for step in 31..=60 {
            tracker.on_event(&position(step * 1000, 200_000), 100);
        }
        let record = tracker
            .on_event(&now_playing(&item(2, 200)), 200)
            .expect("recorded");
        assert_eq!(record.listened_ms, 30_000, "the 30 s jump must not count");
    }

    #[test]
    fn completed_at_ninety_percent() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 100), 90);
        let record = tracker
            .on_event(&now_playing(&item(2, 100)), 200)
            .expect("recorded");
        assert!(record.completed);

        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 100), 80);
        let record = tracker
            .on_event(&now_playing(&item(2, 100)), 200)
            .expect("recorded");
        assert!(!record.completed);
    }

    #[test]
    fn crossfaded_end_is_completed() {
        let mut crossfading = playback_state(true);
        crossfading.crossfade_ms = 10_000;
        let mut tracker = HistoryTracker::default();
        tracker.on_event(&now_playing(&item(1, 60)), 100);
        tracker.on_event(&EngineEvent::State(crossfading), 100);
        for step in 1..=50 {
            tracker.on_event(&position(step * 1000, 60_000), 100);
        }
        let record = tracker
            .on_event(&now_playing(&item(2, 60)), 200)
            .expect("recorded");
        assert!(
            record.completed,
            "handing over 10 s early is still a full play"
        );

        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 60), 50);
        let record = tracker
            .on_event(&now_playing(&item(2, 60)), 200)
            .expect("recorded");
        assert!(
            !record.completed,
            "without a crossfade, 50 of 60 s is a skip"
        );
    }

    #[test]
    fn short_track_natural_end_is_completed() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 4), 3);
        let record = tracker
            .on_event(&EngineEvent::NowPlaying(None), 200)
            .expect("recorded");
        assert!(record.completed, "a track played to its end is completed");
    }

    #[test]
    fn repeat_one_records_two_plays() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        let first = tracker
            .on_event(&now_playing(&item(1, 200)), 200)
            .expect("first");
        play_seconds(&mut tracker, &item(1, 200), 40);
        let second = tracker
            .on_event(&EngineEvent::NowPlaying(None), 400)
            .expect("second");
        assert_eq!(first.track_id, TrackRef::tidal(1));
        assert_eq!(second.track_id, TrackRef::tidal(1));
    }

    /// Review Focus: replaying after the queue ends must be recorded. The
    /// engine announces `NowPlaying(None)` at the end and only `State` when
    /// play resumes, so the tracker must start from `state.current`.
    #[test]
    fn replay_after_queue_end_is_recorded() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        tracker.on_event(&EngineEvent::NowPlaying(None), 200);

        tracker.on_event(&state_with_current(true, &item(1, 200)), 300);
        for step in 1..=40 {
            tracker.on_event(&position(step * 1000, 200_000), 300);
        }
        let record = tracker
            .on_event(&now_playing(&item(2, 200)), 400)
            .expect("recorded");
        assert_eq!(record.track_id, TrackRef::tidal(1));
        assert_eq!(record.listened_ms, 40_000);
        assert_eq!(record.started_at, 300);
    }

    #[test]
    fn restore_paused_does_not_start_a_play() {
        let mut tracker = HistoryTracker::default();
        tracker.on_event(&now_playing(&item(1, 200)), 100);
        tracker.on_event(&state(false), 100);
        assert_eq!(tracker.in_flight(), None);
        assert_eq!(tracker.finish(), None);
    }

    #[test]
    fn in_flight_reflects_the_current_play() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 20);
        let record = tracker.in_flight().expect("in flight");
        assert_eq!(record.track_id, TrackRef::tidal(1));
        assert_eq!(record.listened_ms, 20_000);
        assert!(!record.completed);
    }

    #[test]
    fn finish_records_the_current_play() {
        let mut tracker = HistoryTracker::default();
        play_seconds(&mut tracker, &item(1, 200), 40);
        let record = tracker.finish().expect("recorded");
        assert_eq!(record.listened_ms, 40_000);
        assert_eq!(tracker.finish(), None, "finishing twice must not duplicate");
    }

    use std::fs;

    fn temp_dir() -> PathBuf {
        let dir = crate::test_dirs::scratch_path("history-test");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn store(dir: &Path, max_entries: usize, enabled: bool) -> HistoryStore {
        HistoryStore::start(dir.join("history.jsonl"), max_entries, enabled)
    }

    /// Record `seconds` of a play, then finalize it with a transition.
    fn record_play(store: &HistoryStore, id: u64, seconds: u64) {
        let track = item(id, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=seconds {
            store.record(&position(step * 1000, 200_000));
        }
        store.record(&now_playing(&item(id + 1000, 200)));
    }

    #[test]
    fn finalized_plays_round_trip_newest_first() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        record_play(&store, 1, 40);
        record_play(&store, 2, 40);
        store.record(&EngineEvent::NowPlaying(None));

        let (items, total) = store.page(0, 10);
        assert_eq!(total, 2);
        assert_eq!(
            items.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>(),
            vec![TrackRef::tidal(2), TrackRef::tidal(1)]
        );
        assert_eq!(items[0].listened_ms, 40_000);
        let lines = fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert_eq!(lines.lines().count(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: the in-flight play shows in the page (not yet in stats).
    #[test]
    fn in_flight_is_prepended_in_the_page() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let track = item(1, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }

        let (items, total) = store.page(0, 10);
        assert_eq!(total, 1);
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        assert_eq!(items[0].listened_ms, 40_000);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_lines_are_skipped() {
        let dir = temp_dir();
        let path = dir.join("history.jsonl");
        fs::write(
            &path,
            "not json\n{\"track_id\":1,\"title\":\"T1\",\"artist\":\"A\",\"album\":\"B\",\"duration_secs\":200,\"started_at\":1,\"listened_ms\":40000,\"completed\":true}\n\n",
        )
        .unwrap();
        let store = store(&dir, 100, true);
        let (items, total) = store.page(0, 10);
        assert_eq!(total, 1);
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        let _ = fs::remove_dir_all(dir);
    }

    /// The exact shape `history.jsonl` had after 1.0's versioning step:
    /// `version: 1`, ref ids and `{ ref, name }` links, a bare cover UUID.
    #[test]
    fn the_1x_writer_line_loads() {
        let line = r#"{"version":1,"track_id":"tidal:12","title":"T12","artist":"A","album":"B","duration_secs":200,"cover":"0f8fad5b-d9cb-469f-a165-70867728950e","started_at":1,"listened_ms":40000,"completed":true,"artist_refs":[{"ref":"tidal:56","name":"A"}],"album_id":"tidal:34"}"#;
        let record = from_line(line).expect("1.x line");
        assert_eq!(record.track_id, TrackRef::tidal(12));
        assert_eq!(
            record.cover,
            Some(art("0f8fad5b-d9cb-469f-a165-70867728950e"))
        );
        assert_eq!(record.album_id, Some(AlbumRef::tidal(34)));
        assert_eq!(record.artist_refs[0].artist, ArtistRef::tidal(56));
        assert_eq!(record.listened_ms, 40_000);
    }

    /// A line as 0.4 wrote it (bare numbers, `{ id, name }` links) loads; new
    /// lines carry a version and `tidal:` refs; the History page's records
    /// carry the same refs.
    #[test]
    fn lines_are_written_as_refs_and_older_lines_still_load() {
        let dir = temp_dir();
        let path = dir.join("history.jsonl");
        fs::write(
            &path,
            "{\"track_id\":1,\"title\":\"T1\",\"artist\":\"A\",\"album\":\"B\",\"duration_secs\":200,\"cover\":null,\"started_at\":1,\"listened_ms\":40000,\"completed\":true,\"artist_refs\":[{\"id\":7,\"name\":\"A\"}],\"album_id\":8}\n",
        )
        .unwrap();
        let store = store(&dir, 100, true);
        let (items, _) = store.page(0, 10);
        assert_eq!(
            items[0].artist_refs,
            vec![ArtistLink {
                artist: ArtistRef::tidal(7),
                name: "A".into()
            }]
        );
        assert_eq!(items[0].album_id, Some(AlbumRef::tidal(8)));

        record_play(&store, 2, 40);
        store.record(&EngineEvent::NowPlaying(None));
        assert_eq!(store.page(0, 10).1, 2);
        let text = fs::read_to_string(&path).unwrap();
        let newest: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(newest["version"], HISTORY_VERSION);
        assert_eq!(newest["track_id"], "tidal:2");

        let wire = serde_json::to_value(&items[0]).unwrap();
        assert_eq!(wire["track_id"], "tidal:1");
        assert_eq!(wire["album_id"], "tidal:8");
        assert_eq!(wire["artist_refs"][0]["ref"], "tidal:7");
        assert!(wire.get("version").is_none());

        // A rewrite (cap trim) turns the older line into the current form.
        rewrite(&path, &store.records.lock().unwrap().clone()).unwrap();
        let first: serde_json::Value =
            serde_json::from_str(fs::read_to_string(&path).unwrap().lines().next().unwrap())
                .unwrap();
        assert_eq!(first["track_id"], "tidal:1");
        assert_eq!(first["artist_refs"][0]["ref"], "tidal:7");
        assert_eq!(first["album_id"], "tidal:8");
        let _ = fs::remove_dir_all(dir);
    }

    /// The file line for a TIDAL play holds exactly what 1.0 writes, with the
    /// cover now a ref; every 1.x shape still reads.
    #[test]
    fn file_lines_keep_the_1x_id_shapes_and_take_the_cover_ref() {
        let uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let mut played = record(12, "A", "B", 1, 1_000);
        played.cover = Some(art(uuid));
        played.album_id = Some(AlbumRef::tidal(34));
        played.artist_refs = vec![ArtistLink {
            artist: ArtistRef::tidal(56),
            name: "A".into(),
        }];
        let line = to_line(&played).unwrap();
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["track_id"], "tidal:12");
        assert_eq!(value["album_id"], "tidal:34");
        assert_eq!(
            value["artist_refs"],
            serde_json::json!([{ "ref": "tidal:56", "name": "A" }])
        );
        assert_eq!(value["cover"], format!("tidal:{uuid}"));
        assert_eq!(from_line(&line).unwrap(), played);

        let legacy = r#"{"track_id":12,"title":"T12","artist":"A","album":"B","duration_secs":200,"cover":"https://images.tidal.com/x/y.jpg","started_at":1,"listened_ms":1000,"completed":true,"artist_refs":[{"id":56,"name":"A"}],"album_id":34}"#;
        let read = from_line(legacy).unwrap();
        assert_eq!(read.cover, Some(art("https://images.tidal.com/x/y.jpg")));
        assert_eq!(read.artist_refs[0].artist, ArtistRef::tidal(56));
        assert_eq!(read.album_id, Some(AlbumRef::tidal(34)));

        // A cover 1.x could not offer (a number) is dropped, not fatal.
        let broken_cover = r#"{"track_id":12,"title":"T","artist":"A","album":"B","duration_secs":1,"cover":42,"started_at":1,"listened_ms":1,"completed":true}"#;
        assert_eq!(from_line(broken_cover).unwrap().cover, None);

        // A line from another source is kept as it was written.
        let local = r#"{"track_id":"local:abc","title":"T","artist":"A","album":"B","duration_secs":1,"started_at":1,"listened_ms":1,"completed":true}"#;
        assert_eq!(from_line(local).unwrap().track_id.source(), "local");
        assert!(from_line(r#"{"track_id":"not a ref","title":"T"}"#).is_err());
    }

    /// A play from any source reaches the history page and the file, and a
    /// dedicated line keeps its ref.
    #[test]
    fn a_non_tidal_play_is_recorded_and_reloaded() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let local = QueueItem {
            track_id: TrackRef::new("local", "f3k9a").unwrap(),
            title: "Local".into(),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 200,
            cover: ArtRef::parse("local:cover1").ok(),
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        };
        store.record(&now_playing(&local));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }
        store.record(&EngineEvent::NowPlaying(None));

        let (items, total) = store.page(0, 10);
        assert_eq!(total, 1);
        assert_eq!(items[0].track_id, local.track_id);
        assert_eq!(items[0].cover, local.cover);
        let text = fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert!(text.contains(r#""track_id":"local:f3k9a""#), "{text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prunes_oldest_beyond_max_entries() {
        let dir = temp_dir();
        let store = store(&dir, 2, true);
        record_play(&store, 1, 40);
        record_play(&store, 2, 40);
        record_play(&store, 3, 40);
        store.record(&EngineEvent::NowPlaying(None));

        let (items, total) = store.page(0, 10);
        assert_eq!(total, 2);
        assert_eq!(
            items.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>(),
            vec![TrackRef::tidal(3), TrackRef::tidal(2)]
        );
        let lines = fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert_eq!(lines.lines().count(), 2, "the file must be pruned too");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clear_removes_the_file_and_memory() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        record_play(&store, 1, 40);
        store.record(&EngineEvent::NowPlaying(None));
        assert_eq!(
            store.page(0, 10).1,
            1,
            "the page read also drains the writer"
        );
        assert!(dir.join("history.jsonl").exists());

        store.clear();

        assert_eq!(store.page(0, 10).1, 0);
        assert!(!dir.join("history.jsonl").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn disabled_store_records_nothing() {
        let dir = temp_dir();
        let store = store(&dir, 100, false);
        record_play(&store, 1, 40);
        store.record(&EngineEvent::NowPlaying(None));
        assert_eq!(store.page(0, 10).1, 0);

        store.set_enabled(true);
        record_play(&store, 2, 40);
        store.record(&EngineEvent::NowPlaying(None));
        assert_eq!(store.page(0, 10).1, 1);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus (smoke 10.3 #8): clearing must drop the in-flight play,
    /// not just the finalized log, or the current track stays "recently played".
    #[test]
    fn clear_drops_the_in_flight_play() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let track = item(1, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }
        assert_eq!(store.page(0, 10).1, 1);

        store.clear();

        assert_eq!(
            store.page(0, 10).1,
            0,
            "the in-flight play must not survive a clear"
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus (smoke 10.3 #8): turning history off mid-play drops the
    /// in-flight play; re-enabling resumes on the next state event.
    #[test]
    fn disabling_history_drops_the_in_flight_play() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let track = item(1, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }
        assert_eq!(store.page(0, 10).1, 1);

        store.set_enabled(false);

        assert_eq!(
            store.page(0, 10).1,
            0,
            "disabled history must not show the in-flight play"
        );

        store.set_enabled(true);
        store.record(&state_with_current(true, &track));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }
        let (items, total) = store.page(0, 10);
        assert_eq!(total, 1, "tracking resumes after re-enabling");
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: exit must flush the in-flight play.
    #[test]
    fn finalize_now_flushes_the_in_flight_play() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let track = item(1, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }

        store.finalize_now();

        let (items, total) = store.page(0, 10);
        assert_eq!(total, 1);
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn page_paginates() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        record_play(&store, 1, 40);
        record_play(&store, 2, 40);
        record_play(&store, 3, 40);
        store.record(&EngineEvent::NowPlaying(None));

        let (items, total) = store.page(1, 1);
        assert_eq!(total, 3);
        assert_eq!(
            items.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>(),
            vec![TrackRef::tidal(2)]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn set_max_entries_applies_to_later_appends() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        store.set_max_entries(1);
        record_play(&store, 1, 40);
        record_play(&store, 2, 40);
        store.record(&EngineEvent::NowPlaying(None));
        assert_eq!(store.page(0, 10).1, 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unwritable_path_does_not_panic() {
        let dir = temp_dir();
        let blocker = dir.join("blocked");
        fs::write(&blocker, "file").unwrap();
        let store = HistoryStore::start(blocker.join("history.jsonl"), 100, true);
        record_play(&store, 1, 40);
        store.record(&EngineEvent::NowPlaying(None));
        store.finalize_now();
        let _ = fs::remove_dir_all(dir);
    }

    use std::collections::VecDeque;

    fn record(
        id: u64,
        artist: &str,
        album: &str,
        started_at: i64,
        listened_ms: u64,
    ) -> HistoryRecord {
        HistoryRecord {
            track_id: TrackRef::tidal(id),
            title: format!("T{id}"),
            artist: artist.into(),
            album: album.into(),
            duration_secs: 200,
            cover: None,
            started_at,
            listened_ms,
            completed: true,
            artist_refs: Vec::new(),
            album_id: None,
        }
    }

    fn art(text: &str) -> ArtRef {
        ArtRef::from_legacy_str(text).expect("test art ref")
    }

    fn stats_of(records: Vec<HistoryRecord>, now: i64, offset_minutes: i32) -> Stats {
        compute_stats(&VecDeque::from(records), now, offset_minutes)
    }

    /// The local mixes hear every finished play and a cleared log; `local_plays` lists the
    /// local records and `other_plays` the rest, by title and first artist.
    #[test]
    fn the_observer_hears_plays_of_every_source_and_a_clear() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let heard = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&heard);
        store.set_observer(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        let mut local = record(1, "A", "X", 10, 60_000);
        local.track_id = TrackRef::new("local", "k1").unwrap();
        store.append(local.clone());
        let mut tidal = record(2, "A, B", "X", 20, 60_000);
        store.append(tidal.clone());
        tidal.artist_refs = vec![ArtistLink {
            artist: ArtistRef::tidal(5),
            name: "Earth, Wind & Fire".to_owned(),
        }];
        store.append(tidal.clone());
        assert_eq!(heard.load(Ordering::SeqCst), 3);

        let plays = store.local_plays();
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].track, local.track_id);
        assert_eq!((plays[0].at, plays[0].completed), (10, local.completed));
        let others = store.other_plays();
        let artists: Vec<&str> = others.iter().map(|play| play.artist.as_str()).collect();
        // The links say where a name ends; an older record has only the joined line.
        assert_eq!(artists, ["Earth, Wind & Fire", "A"]);
        assert_eq!((others[0].title.clone(), others[0].at), (tidal.title, 20));

        store.clear();
        assert_eq!(heard.load(Ordering::SeqCst), 4);
        assert!(store.local_plays().is_empty() && store.other_plays().is_empty());
    }

    #[test]
    fn count_plays_counts_requested_ids_only() {
        let records = VecDeque::from(vec![
            record(1, "A", "X", 10, 60_000),
            record(2, "A", "X", 20, 60_000),
            record(1, "A", "X", 30, 60_000),
        ]);
        let counts = count_plays(&records, &[TrackRef::tidal(1), TrackRef::tidal(3)]);
        assert_eq!(counts.len(), 2);
        assert_eq!(counts[&TrackRef::tidal(1)], 2);
        assert_eq!(counts[&TrackRef::tidal(3)], 0, "an unplayed id counts zero");
    }

    /// The Artists page's panel: an artist's plays by its id, whichever credit names it,
    /// most plays first; a play that names the artist only by name does not count.
    #[test]
    fn artist_top_tracks_counts_the_plays_crediting_the_artist() {
        let credited = |id: u64, artists: &[u64], at: i64| {
            let mut played = record(id, "A", "X", at, 60_000);
            played.artist_refs = artists
                .iter()
                .map(|artist| ArtistLink {
                    artist: ArtistRef::tidal(*artist),
                    name: format!("Artist {artist}"),
                })
                .collect();
            played
        };
        let records = VecDeque::from(vec![
            credited(1, &[7], 10),
            credited(2, &[8, 7], 20),
            credited(2, &[8, 7], 30),
            credited(3, &[8], 40),
            record(4, "Artist 7", "X", 50, 60_000),
        ]);
        let top = artist_top_tracks(&records, &ArtistRef::tidal(7), 10);
        let ranked: Vec<_> = top.iter().map(|t| (t.track_id.clone(), t.plays)).collect();
        assert_eq!(
            ranked,
            [(TrackRef::tidal(2), 2), (TrackRef::tidal(1), 1)],
            "a featured credit counts; a name-only play does not"
        );
        assert_eq!(
            artist_top_tracks(&records, &ArtistRef::tidal(7), 1).len(),
            1
        );
        assert!(artist_top_tracks(&records, &ArtistRef::tidal(9), 10).is_empty());
    }

    #[test]
    fn totals_and_windows() {
        let now = 2_000_000_000;
        let stats = stats_of(
            vec![
                record(1, "A", "X", now - 86_400, 60_000),      // 1 day ago
                record(2, "A", "X", now - 10 * 86_400, 30_000), // 10 days ago
                record(3, "B", "Y", now - 40 * 86_400, 10_000), // 40 days ago
            ],
            now,
            0,
        );
        assert_eq!(stats.total_listened_ms, 100_000);
        assert_eq!(stats.listened_ms_7d, 60_000);
        assert_eq!(stats.listened_ms_30d, 90_000);
        assert_eq!(stats.total_plays, 3);
        assert_eq!(stats.plays_7d, 1);
        assert_eq!(stats.plays_30d, 2);
    }

    #[test]
    fn top_lists_sort_by_plays_then_time() {
        let now = 2_000_000_000;
        let stats = stats_of(
            vec![
                record(1, "A", "X", now, 10_000),
                record(2, "A", "Y", now, 10_000),
                record(3, "B", "Y", now, 10_000),
                record(4, "C", "Z", now, 90_000),
            ],
            now,
            0,
        );
        // Ties on plays break by listened time: C (90k) before B (10k), and
        // Z (90k) before X (10k).
        let artists: Vec<_> = stats.top_artists.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(artists, vec!["A", "C", "B"]);
        let albums: Vec<_> = stats.top_albums.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(albums, vec!["Y", "Z", "X"]);
        assert_eq!(stats.top_tracks[0].track_id, TrackRef::tidal(1));
    }

    #[test]
    fn daily_buckets_use_the_offset() {
        // 2026-10-04T12:00:00Z.
        let now = 1_791_115_200;
        // 2026-10-03T23:30:00Z: UTC+1 (offset -60) is already Oct 4.
        let late = record(1, "A", "X", now - 12 * 3600 - 1800, 60_000);

        let utc = stats_of(vec![late.clone()], now, 0);
        assert_eq!(utc.daily.last().unwrap().date, "2026-10-04");
        assert_eq!(utc.daily.last().unwrap().plays, 0);
        assert_eq!(utc.daily[utc.daily.len() - 2].plays, 1);

        let ahead = stats_of(vec![late], now, -60);
        assert_eq!(ahead.daily.last().unwrap().date, "2026-10-04");
        assert_eq!(ahead.daily.last().unwrap().plays, 1);
    }

    #[test]
    fn hours_weekdays_and_distinct_counts() {
        // 2026-10-04T12:00:00Z, a Sunday.
        let now = 1_791_115_200;
        let mut early = record(1, "A", "X", now - 12 * 3600 + 1800, 60_000); // 00:30Z
        early.completed = false;
        let stats = stats_of(
            vec![
                record(2, "B", "Y", now, 60_000),
                record(2, "B", "Y", now - 86_400, 60_000),
                early,
            ],
            now,
            -60,
        );
        // UTC+1: 13:00 twice, 01:30 once.
        assert_eq!(stats.hourly[13], 2);
        assert_eq!(stats.hourly[1], 1);
        assert_eq!(stats.hourly.iter().sum::<u64>(), 3);
        // Sunday (index 6) twice, Saturday once.
        assert_eq!(stats.weekdays, vec![0, 0, 0, 0, 0, 1, 2]);
        assert_eq!(
            (
                stats.distinct_tracks,
                stats.distinct_artists,
                stats.distinct_albums
            ),
            (2, 2, 2)
        );
        assert_eq!(stats.completed_plays, 2);
    }

    #[test]
    fn top_entries_carry_the_newest_play() {
        let now = 2_000_000_000;
        let old_cover = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let new_cover = "1f8fad5b-d9cb-469f-a165-70867728950e";
        let mut old = record(1, "A", "X", now - 100, 10_000);
        old.cover = Some(art(old_cover));
        let mut new = record(2, "A", "X", now, 10_000);
        new.cover = Some(art(new_cover));
        let stats = stats_of(vec![new, old], now, 0);
        assert_eq!(stats.top_artists[0].track_id, TrackRef::tidal(2));
        assert_eq!(stats.top_albums[0].cover, Some(art(new_cover)));
        let track = stats
            .top_tracks
            .iter()
            .find(|t| t.track_id == TrackRef::tidal(1))
            .unwrap();
        assert_eq!(track.album, "X");
        assert_eq!(track.cover, Some(art(old_cover)));
    }

    #[test]
    fn streaks_tolerate_a_quiet_today() {
        let today = 20_000;
        let days: HashSet<i64> = [today - 1, today - 2, today - 3, today - 10, today - 11].into();
        assert_eq!(streaks(&days, today), (3, 3));
        let days: HashSet<i64> = [today - 2, today - 3].into();
        assert_eq!(streaks(&days, today), (0, 2));
        let days: HashSet<i64> = (0..5).map(|i| today - i).collect();
        assert_eq!(streaks(&days, today), (5, 5));
        assert_eq!(streaks(&HashSet::new(), today), (0, 0));
    }

    #[test]
    fn date_from_day_matches_known_dates() {
        assert_eq!(date_from_day(0), "1970-01-01");
        assert_eq!(date_from_day(-1), "1969-12-31");
        assert_eq!(date_from_day(20_730), "2026-10-04");
    }

    /// PM-D1: stats at the 10k cap. The spec's 50 ms gate is an idle-machine
    /// measurement; this bound is deliberately looser so parallel workspace
    /// runs (which measured 65 ms under contention) stay green while still
    /// catching an order-of-magnitude regression.
    #[test]
    fn stats_over_ten_thousand_records_stays_fast() {
        let now = 2_000_000_000;
        let records: Vec<HistoryRecord> = (0..10_000)
            .map(|i| {
                record(
                    i,
                    "Artist",
                    "Album",
                    now - (i as i64 % 100) * 86_400,
                    60_000,
                )
            })
            .collect();
        let started = std::time::Instant::now();
        let stats = stats_of(records, now, 0);
        assert_eq!(stats.total_plays, 10_000);
        assert!(
            started.elapsed() < Duration::from_millis(250),
            "stats took {:?}",
            started.elapsed()
        );
    }

    /// PM-D1/§9: measure one append at the 10k cap (trimming rewrites the
    /// file). The bound is deliberately loose; the recorded figure justifies
    /// keeping the immediate rewrite instead of a rotation scheme.
    #[test]
    fn append_at_the_cap_stays_fast() {
        let dir = temp_dir();
        let path = dir.join("history.jsonl");
        let mut text = String::new();
        for i in 0..10_000u64 {
            let entry = record(i, "Artist", "Album", 2_000_000_000 - i as i64, 60_000);
            text.push_str(&serde_json::to_string(&entry).unwrap());
            text.push('\n');
        }
        fs::write(&path, text).unwrap();
        let store = store(&dir, 10_000, true);
        assert_eq!(store.page(0, 1).1, 10_000, "loaded at the cap");

        let started = std::time::Instant::now();
        record_play(&store, 99_999, 40);
        store.record(&EngineEvent::NowPlaying(None));
        let (_, total) = store.page(0, 1);
        assert_eq!(total, 10_000);
        eprintln!("cap append + trim rewrite took {:?}", started.elapsed());
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "cap append took {:?}",
            started.elapsed()
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: the in-flight play is in the page but not the stats.
    #[test]
    fn in_flight_is_not_counted_in_stats() {
        let dir = temp_dir();
        let store = store(&dir, 100, true);
        let track = item(1, 200);
        store.record(&now_playing(&track));
        store.record(&state(true));
        for step in 1..=40 {
            store.record(&position(step * 1000, 200_000));
        }
        assert_eq!(store.stats(0).total_plays, 0);
        let _ = fs::remove_dir_all(dir);
    }
}
