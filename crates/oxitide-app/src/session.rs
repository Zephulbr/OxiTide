use std::fs;
use std::path::{Path, PathBuf};

use oxitide_audio::engine::StreamMeta;
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_core::refs::lenient;
use oxitide_core::{AlbumRef, ArtRef, ArtistLink, PlaylistRef, TrackRef};
use serde::{Deserialize, Serialize};

/// 2: ids are written as refs (`tidal:<n>` for TIDAL). Version 1 files (bare
/// numbers) still load.
pub const SESSION_VERSION: u32 = 2;
/// The oldest version `load` reads.
const OLDEST_SESSION_VERSION: u32 = 1;

/// One queue item as persisted. `explicit`/`ai` are reserved for the Track 10.5
/// content filters; they are `None` until that plan populates them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionItem {
    pub track_id: TrackRef,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_secs: u32,
    #[serde(default, with = "lenient::opt_art")]
    pub cover: Option<ArtRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<bool>,
    /// Name-link ids (see `QueueItem`); absent in sessions saved before them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artist_refs: Vec<ArtistLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<AlbumRef>,
    /// An Autoplay suggestion (`QueueItem::autoplay`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autoplay: bool,
    /// The place in the context's original order (`QueueItem::ordinal`), so
    /// a restored shuffled queue can still be unshuffled; absent in sessions
    /// saved before it (that queue keeps its order when shuffle goes off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<u32>,
}

impl From<&QueueItem> for SessionItem {
    fn from(item: &QueueItem) -> Self {
        Self {
            track_id: item.track_id.clone(),
            title: item.title.clone(),
            artist: item.artist.clone(),
            album: item.album.clone(),
            duration_secs: item.duration_secs,
            cover: item.cover.clone(),
            explicit: None,
            ai: None,
            artist_refs: item.artist_refs.clone(),
            album_id: item.album_id.clone(),
            autoplay: item.autoplay,
            ordinal: item.ordinal,
        }
    }
}

impl From<SessionItem> for QueueItem {
    fn from(item: SessionItem) -> Self {
        Self {
            track_id: item.track_id,
            title: item.title,
            artist: item.artist,
            album: item.album,
            duration_secs: item.duration_secs,
            cover: item.cover,
            artist_refs: item.artist_refs,
            album_id: item.album_id,
            autoplay: item.autoplay,
            ordinal: item.ordinal,
        }
    }
}

/// What started the queue, for the player bar's "From …" line. The UI owns
/// the shape: `kind` is its source kind, `route` the page the name opens (a
/// UI `Route`, re-validated on restore), and `track_ids` the tracks the source
/// queued, so later additions are not credited to it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayFrom {
    pub kind: String,
    pub name: String,
    pub route: Option<serde_json::Value>,
    pub track_ids: Vec<TrackRef>,
}

/// `Option<PlaylistRef>` that reads 2.0 refs, the 1.x bare playlist UUID, and
/// treats anything else as "no play source", so one odd value cannot brick the
/// whole session file.
mod opt_playlist {
    use oxitide_core::PlaylistRef;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        value: &Option<PlaylistRef>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PlaylistRef>, D::Error> {
        Ok(Option::<serde_json::Value>::deserialize(deserializer)?
            .and_then(|value| value.as_str().and_then(PlaylistRef::from_legacy_str)))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub version: u32,
    pub queue: Vec<SessionItem>,
    pub current_index: Option<usize>,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// The playlist that started the queue (sidebar marker); kept beside
    /// `play_from` so sessions saved before it still restore the marker.
    #[serde(with = "opt_playlist")]
    pub play_source: Option<PlaylistRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_from: Option<PlayFrom>,
    /// The last stream actually served for the current track, so a paused
    /// restore can still render the detailed quality readout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamMeta>,
    pub saved_at: u64,
    /// The TIDAL user a parked session belongs to (`park`); `None` in the
    /// live `session.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u64>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            version: SESSION_VERSION,
            queue: Vec::new(),
            current_index: None,
            position_ms: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            stream: None,
            play_source: None,
            play_from: None,
            saved_at: 0,
            owner: None,
        }
    }
}

/// `<config dir>/session.json`, beside `config.toml`.
pub fn session_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("session.json"))
}

/// Read `path`; a missing file yields `None`, and a malformed or
/// future-version file is renamed `.bak` (so it cannot brick startup) and
/// yields `None`. An older supported version loads as is (its bare-number
/// ids read like refs) and is rewritten in the current form on the next save.
pub fn load(path: &Path) -> Option<Session> {
    let text = fs::read_to_string(path).ok()?;
    match parse(&text) {
        Ok(session) => Some(session),
        Err(SessionReadError::Unsupported(version)) => {
            tracing::warn!("unsupported session version {version}; backing up");
            backup(path);
            None
        }
        Err(SessionReadError::Malformed(e)) => {
            tracing::warn!(
                "malformed session at {} ({:?} at line {}, column {})",
                path.display(),
                e.classify(),
                e.line(),
                e.column()
            );
            backup(path);
            None
        }
    }
}

/// Why a session file's text did not read.
#[derive(Debug)]
pub enum SessionReadError {
    /// A version this build does not read (a newer build wrote it).
    Unsupported(u32),
    Malformed(serde_json::Error),
}

/// The tolerant reader without the file around it: a supported version (its
/// bare-number ids read like refs) comes back in the current version. `load`
/// adds the `.bak` fallback; the release build's first run (`migrate.rs`)
/// reads 1.x files through this and never renames them.
pub fn parse(text: &str) -> Result<Session, SessionReadError> {
    let mut session = serde_json::from_str::<Session>(text).map_err(SessionReadError::Malformed)?;
    if !(OLDEST_SESSION_VERSION..=SESSION_VERSION).contains(&session.version) {
        return Err(SessionReadError::Unsupported(session.version));
    }
    session.version = SESSION_VERSION;
    Ok(session)
}

/// The text `save` writes.
pub fn encode(session: &Session) -> Result<String, String> {
    serde_json::to_string(session).map_err(|e| e.to_string())
}

/// Atomic write (temp file + rename), the `config.rs` pattern. Compact JSON:
/// the file holds the whole queue and is rewritten while playing.
pub fn save(path: &Path, session: &Session) -> Result<(), String> {
    let text = encode(session)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove the session file; a missing file is not an error.
pub fn clear(path: &Path) {
    if let Err(e) = fs::remove_file(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!("failed to clear session: {e}");
        }
    }
}

/// `session.parked.json`: the queue of the account that last logged out.
pub fn parked_path() -> Option<PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("session.parked.json"))
}

/// Logout: move the live session aside, tagged with its account, so the same
/// account gets its queue back on the next login and no other account does.
/// Without an owner (no client) the session is only cleared.
pub fn park(live: &Path, parked: &Path, owner: Option<u64>) {
    let session = owner.and_then(|owner| {
        load(live).map(|session| Session {
            owner: Some(owner),
            ..session
        })
    });
    clear(live);
    match session {
        Some(session) if !session.queue.is_empty() => {
            if let Err(e) = save(parked, &session) {
                tracing::warn!("failed to park the session: {e}");
            }
        }
        _ => clear(parked),
    }
}

/// Login: bring back the parked session when it belongs to `user`. A parked
/// session of another account is deleted, never restored.
pub fn unpark(live: &Path, parked: &Path, user: u64) {
    let Some(session) = load(parked) else { return };
    clear(parked);
    if session.owner != Some(user) {
        return;
    }
    if let Err(e) = save(
        live,
        &Session {
            owner: None,
            ..session
        },
    ) {
        tracing::warn!("failed to restore the parked session: {e}");
    }
}

fn backup(path: &Path) {
    let backup = path.with_extension("json.bak");
    let _ = fs::rename(path, &backup);
}

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oxitide_audio::engine::{EngineEvent, PlaybackState};

use crate::config::ContentConfig;
use crate::track_flags::{is_blocked, TrackFlagsStore};

/// Caps how often position-only updates are written. State changes (track,
/// queue, pause, shuffle, repeat) are urgent and flush on the next saver wake
/// (the loop polls at most every 100 ms); this window only paces position ticks.
/// Track 13 (EF-D3): 30 s, so a long play no longer rewrites the whole queue
/// every 3 s; a crash loses at most 30 s of position, never the queue.
pub const SESSION_DEBOUNCE: Duration = Duration::from_secs(30);

#[allow(clippy::large_enum_variant)]
enum SaverMsg {
    Event(EngineEvent),
    SetPlaySource(Option<PlaylistRef>, Option<PlayFrom>),
    Flush(Sender<()>),
    Park {
        parked: PathBuf,
        owner: Option<u64>,
        ack: Sender<()>,
    },
    Clear,
    /// Write nothing until told otherwise: a restore has replaced the file.
    Hold(bool, Sender<()>),
}

/// Writes `session.json` from engine events on a dedicated thread so the event
/// listener never does disk I/O. `flush_now` makes an exit write synchronous.
pub struct SessionSaver {
    tx: Sender<SaverMsg>,
    flags: Arc<Mutex<Option<Arc<TrackFlagsStore>>>>,
}

impl SessionSaver {
    pub fn start(path: PathBuf, debounce: Duration) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let flags = Arc::new(Mutex::new(None));
        let worker_flags = flags.clone();
        thread::Builder::new()
            .name("oxitide-session".into())
            .spawn(move || saver_main(path, debounce, worker_flags, rx))
            .expect("spawn session saver");
        Self { tx, flags }
    }

    /// Wire the flag cache after both services exist (main.rs startup).
    pub fn set_flags(&self, source: Arc<TrackFlagsStore>) {
        *self.flags.lock().unwrap() = Some(source);
    }

    pub fn record(&self, event: &EngineEvent) {
        let _ = self.tx.send(SaverMsg::Event(event.clone()));
    }

    pub fn set_play_source(&self, id: Option<PlaylistRef>, from: Option<PlayFrom>) {
        let _ = self.tx.send(SaverMsg::SetPlaySource(id, from));
    }

    /// Best-effort synchronous flush used on exit; waits briefly for the saver.
    pub fn flush_now(&self) {
        let (ack_tx, ack_rx) = std::sync::mpsc::channel();
        if self.tx.send(SaverMsg::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn clear(&self) {
        let _ = self.tx.send(SaverMsg::Clear);
    }

    /// While held, nothing is written: a restore replaced `session.json` and the app
    /// restarts from it, so the queue still playing must not be saved over it. Waits
    /// briefly for the saver, so no write that was under way lands afterwards.
    pub fn hold(&self, on: bool) {
        let (ack, ack_rx) = std::sync::mpsc::channel();
        if self.tx.send(SaverMsg::Hold(on, ack)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }

    /// Logout: flush, then [`park`] the session for `owner` and forget it.
    /// On the saver thread, so no pending write can recreate the live file
    /// in between. Waits briefly, like `flush_now`.
    pub fn park(&self, parked: PathBuf, owner: Option<u64>) {
        let (ack, ack_rx) = std::sync::mpsc::channel();
        if self.tx.send(SaverMsg::Park { parked, owner, ack }).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn session_from_state(
    state: &PlaybackState,
    play_source: Option<PlaylistRef>,
    play_from: Option<PlayFrom>,
    saved_at: u64,
    flags: Option<&TrackFlagsStore>,
) -> Session {
    Session {
        version: SESSION_VERSION,
        queue: state
            .queue
            .iter()
            .map(|item| {
                let mut saved = SessionItem::from(item);
                let entry = flags.and_then(|store| store.get(&item.track_id));
                if let Some(entry) = entry {
                    saved.explicit = entry.explicit;
                    saved.ai = entry.ai;
                }
                saved
            })
            .collect(),
        current_index: state.current_index,
        position_ms: state.position_ms,
        shuffle: state.shuffle,
        repeat: state.repeat,
        play_source,
        play_from,
        stream: state.stream.clone(),
        saved_at,
        owner: None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilteredQueue {
    pub items: Vec<SessionItem>,
    pub current_index: Option<usize>,
    pub position_ms: u64,
}

/// Drop persisted items the active filters hide (unknown flags pass), then
/// remap the current index: the same item when kept, else the next kept one,
/// else the previous kept one. Dropping the current item resets position.
pub fn filter_session_queue(
    queue: Vec<SessionItem>,
    current_index: Option<usize>,
    position_ms: u64,
    content: &ContentConfig,
) -> FilteredQueue {
    let blocked: Vec<bool> = queue
        .iter()
        .map(|item| is_blocked(item.explicit, item.ai, content))
        .collect();
    if !blocked.iter().any(|blocked| *blocked) {
        return FilteredQueue {
            items: queue,
            current_index,
            position_ms,
        };
    }
    let kept: Vec<usize> = (0..queue.len()).filter(|index| !blocked[*index]).collect();
    let current_kept = current_index
        .and_then(|index| blocked.get(index).copied())
        .is_some_and(|blocked| !blocked);
    let position_ms = if current_kept { position_ms } else { 0 };
    let Some(current) = current_index else {
        let items = queue
            .into_iter()
            .zip(blocked.iter())
            .filter(|(_, blocked)| !**blocked)
            .map(|(item, _)| item)
            .collect();
        return FilteredQueue {
            items,
            current_index: None,
            position_ms,
        };
    };
    let new_current = if current_kept {
        kept.iter().position(|index| *index == current)
    } else {
        kept.iter()
            .position(|index| *index >= current)
            .or(Some(kept.len().saturating_sub(1)))
    };
    let new_current = new_current.filter(|_| !kept.is_empty());
    let items = queue
        .into_iter()
        .zip(blocked.iter())
        .filter(|(_, blocked)| !**blocked)
        .map(|(item, _)| item)
        .collect();
    FilteredQueue {
        items,
        current_index: new_current,
        position_ms,
    }
}

fn saver_main(
    path: PathBuf,
    debounce: Duration,
    flags: Arc<Mutex<Option<Arc<TrackFlagsStore>>>>,
    rx: Receiver<SaverMsg>,
) {
    let mut snapshot: Option<PlaybackState> = None;
    let mut play_source: Option<PlaylistRef> = None;
    let mut play_from: Option<PlayFrom> = None;
    let mut dirty = false;
    let mut urgent = false;
    let mut held = false;
    let mut last_flush = Instant::now();
    loop {
        let wait = if dirty && !urgent {
            debounce
                .saturating_sub(last_flush.elapsed())
                .min(Duration::from_millis(100))
        } else {
            Duration::from_millis(100)
        };
        match rx.recv_timeout(wait) {
            Ok(SaverMsg::Event(EngineEvent::State(state))) => {
                let session_changed = match snapshot.as_ref() {
                    None => true,
                    Some(prev) => {
                        prev.queue_rev != state.queue_rev
                            || prev.current_index != state.current_index
                            || prev.shuffle != state.shuffle
                            || prev.repeat != state.repeat
                            || prev.playing != state.playing
                    }
                };
                if let Some(prev) = snapshot.as_ref() {
                    if prev.position_ms != state.position_ms {
                        dirty = true;
                    }
                }
                if session_changed {
                    dirty = true;
                    urgent = true;
                }
                snapshot = Some(state);
            }
            Ok(SaverMsg::Event(EngineEvent::Position { position_ms, .. })) => {
                if let Some(state) = snapshot.as_mut() {
                    state.position_ms = position_ms;
                    dirty = true;
                }
            }
            Ok(SaverMsg::Event(_)) => {}
            Ok(SaverMsg::SetPlaySource(id, from)) => {
                play_source = id;
                play_from = from;
                dirty = true;
                urgent = true;
            }
            Ok(SaverMsg::Hold(on, ack)) => {
                held = on;
                let _ = ack.send(());
            }
            Ok(SaverMsg::Flush(ack)) => {
                if dirty && !held {
                    write_snapshot(&path, snapshot.as_ref(), &play_source, &play_from, &flags);
                    dirty = false;
                    urgent = false;
                    last_flush = Instant::now();
                }
                let _ = ack.send(());
            }
            Ok(SaverMsg::Park { parked, owner, ack }) => {
                if dirty {
                    write_snapshot(&path, snapshot.as_ref(), &play_source, &play_from, &flags);
                }
                park(&path, &parked, owner);
                snapshot = None;
                play_source = None;
                play_from = None;
                dirty = false;
                urgent = false;
                let _ = ack.send(());
            }
            Ok(SaverMsg::Clear) => {
                clear(&path);
                snapshot = None;
                play_source = None;
                play_from = None;
                dirty = false;
                urgent = false;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if dirty && !held && (urgent || last_flush.elapsed() >= debounce) {
            write_snapshot(&path, snapshot.as_ref(), &play_source, &play_from, &flags);
            dirty = false;
            urgent = false;
            last_flush = Instant::now();
        }
    }
}

fn write_snapshot(
    path: &Path,
    snapshot: Option<&PlaybackState>,
    play_source: &Option<PlaylistRef>,
    play_from: &Option<PlayFrom>,
    flags: &Arc<Mutex<Option<Arc<TrackFlagsStore>>>>,
) {
    let Some(state) = snapshot else { return };
    let saved_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let source = flags.lock().unwrap().clone();
    let session = session_from_state(
        state,
        play_source.clone(),
        play_from.clone(),
        saved_at,
        source.as_deref(),
    );
    if let Err(e) = save(path, &session) {
        tracing::warn!("failed to save session: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_audio::engine::{EngineEvent, PlaybackState};
    use oxitide_core::ArtistRef;
    use oxitide_tidal::stream::Quality;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-session-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(id: u64) -> SessionItem {
        SessionItem {
            track_id: TrackRef::tidal(id),
            title: format!("T{id}"),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 3,
            cover: None,
            explicit: None,
            ai: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    const PLAYLIST: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const COVER: &str = "660f113b-e63f-4c2b-a021-33350ca6948b";

    fn playlist() -> PlaylistRef {
        PlaylistRef::from_legacy_str(PLAYLIST).expect("test playlist ref")
    }

    fn session() -> Session {
        Session {
            version: SESSION_VERSION,
            queue: vec![item(1), item(2), item(3)],
            current_index: Some(1),
            position_ms: 4200,
            shuffle: true,
            repeat: RepeatMode::All,
            play_source: Some(playlist()),
            play_from: Some(PlayFrom {
                kind: "playlist".into(),
                name: "Road trip".into(),
                route: Some(serde_json::json!({ "name": "playlist", "id": PLAYLIST })),
                track_ids: vec![TrackRef::tidal(1), TrackRef::tidal(2), TrackRef::tidal(3)],
            }),
            stream: Some(StreamMeta {
                quality: Some(Quality::Max),
                codec: Some("flac".into()),
                sample_rate: 44_100,
                bit_depth: 24,
                channels: 2,
                bitrate_kbps: Some(1058),
                replay_gain_db: None,
            }),
            saved_at: 1_700_000_000,
            owner: None,
        }
    }

    #[test]
    fn a_parked_session_comes_back_only_for_its_account() {
        let dir = temp_dir();
        let live = dir.join("session.json");
        let parked = dir.join("session.parked.json");
        save(&live, &session()).unwrap();
        park(&live, &parked, Some(7));
        assert!(!live.exists(), "logout leaves no live session");
        assert_eq!(load(&parked).unwrap().owner, Some(7));

        unpark(&live, &parked, 7);
        assert!(!parked.exists());
        assert_eq!(
            load(&live),
            Some(session()),
            "the same account gets its queue back, untagged"
        );

        park(&live, &parked, Some(7));
        unpark(&live, &parked, 8);
        assert!(
            !parked.exists(),
            "another account's login deletes the parked queue"
        );
        assert!(!live.exists(), "and never restores it");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn parking_without_an_owner_or_a_queue_only_clears() {
        let dir = temp_dir();
        let live = dir.join("session.json");
        let parked = dir.join("session.parked.json");
        save(&live, &session()).unwrap();
        park(&live, &parked, None);
        assert!(!live.exists() && !parked.exists());

        save(
            &live,
            &Session {
                queue: Vec::new(),
                ..session()
            },
        )
        .unwrap();
        park(&live, &parked, Some(7));
        assert!(!live.exists() && !parked.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn session_from_state_captures_the_stream_meta() {
        let mut state = playback_state(&[1], Some(0), 0);
        state.stream = Some(StreamMeta {
            quality: Some(Quality::Max),
            codec: Some("flac".into()),
            sample_rate: 44_100,
            bit_depth: 24,
            channels: 2,
            bitrate_kbps: Some(1058),
            replay_gain_db: None,
        });
        let saved = session_from_state(&state, None, None, 100, None);
        assert_eq!(saved.stream.expect("stream").bit_depth, 24);
    }

    #[test]
    fn legacy_session_without_stream_loads_with_none() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let mut value = serde_json::to_value(session()).unwrap();
        value.as_object_mut().unwrap().remove("stream");
        fs::write(&path, value.to_string()).unwrap();
        assert_eq!(load(&path).unwrap().stream, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_session_without_play_from_loads_with_none() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let mut value = serde_json::to_value(session()).unwrap();
        value.as_object_mut().unwrap().remove("play_from");
        fs::write(&path, value.to_string()).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.play_from, None);
        assert_eq!(loaded.play_source, Some(playlist()));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn round_trip_preserves_everything_including_duplicates() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let mut original = session();
        original.queue = vec![item(1), item(2), item(1), item(3)];
        save(&path, &original).unwrap();
        assert_eq!(load(&path), Some(original));
        assert!(
            !dir.join("session.json.tmp").exists(),
            "temp file left behind"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn name_link_ids_survive_a_save_and_old_items_load_without_them() {
        let queued = QueueItem {
            artist_refs: vec![ArtistLink {
                artist: ArtistRef::tidal(7),
                name: "A".into(),
            }],
            album_id: Some(AlbumRef::tidal(8)),
            ..QueueItem::from(item(1))
        };
        let restored = QueueItem::from(SessionItem::from(&queued));
        assert_eq!(restored, queued);

        let legacy: SessionItem = serde_json::from_str(
            r#"{"track_id":1,"title":"T","artist":"A","album":"B","duration_secs":3}"#,
        )
        .unwrap();
        assert!(legacy.artist_refs.is_empty());
        assert_eq!(legacy.album_id, None);
    }

    #[test]
    fn the_autoplay_mark_survives_a_save() {
        let suggested = QueueItem {
            autoplay: true,
            ..QueueItem::from(item(1))
        };
        let stored = SessionItem::from(&suggested);
        let json = serde_json::to_string(&stored).unwrap();
        assert!(json.contains(r#""autoplay":true"#));
        let restored = QueueItem::from(serde_json::from_str::<SessionItem>(&json).unwrap());
        assert_eq!(restored, suggested);
        let plain = serde_json::to_string(&SessionItem::from(&QueueItem::from(item(1)))).unwrap();
        assert!(!plain.contains("autoplay"));
    }

    /// A restored shuffled queue can still be unshuffled (issue #7).
    #[test]
    fn the_original_place_survives_a_save() {
        let placed = QueueItem {
            ordinal: Some(7),
            ..QueueItem::from(item(1))
        };
        let json = serde_json::to_string(&SessionItem::from(&placed)).unwrap();
        assert!(json.contains(r#""ordinal":7"#));
        let restored = QueueItem::from(serde_json::from_str::<SessionItem>(&json).unwrap());
        assert_eq!(restored, placed);
        let plain = serde_json::to_string(&SessionItem::from(&QueueItem::from(item(1)))).unwrap();
        assert!(!plain.contains("ordinal"));
    }

    /// A version 1 file as 0.4 wrote it: bare-number ids, `{ id, name }` links,
    /// a bare playlist UUID and bare `play_from` ids.
    #[test]
    fn a_version_1_session_loads_and_saves_back_as_refs() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        fs::write(
            &path,
            format!(
                r#"{{"version":1,"queue":[{{"track_id":101,"title":"T","artist":"A","album":"B","duration_secs":3,"cover":"{COVER}","artist_refs":[{{"id":7,"name":"A"}}],"album_id":8}},{{"track_id":102,"title":"U","artist":"A","album":"B","duration_secs":4,"cover":null}}],"current_index":1,"position_ms":4200,"shuffle":false,"repeat":"off","play_source":"{PLAYLIST}","play_from":{{"kind":"album","name":"B","route":null,"track_ids":[101,102]}},"saved_at":1700000000}}"#
            ),
        )
        .unwrap();
        let loaded = load(&path).expect("a version 1 session must load");
        assert_eq!(loaded.version, SESSION_VERSION);
        assert_eq!(loaded.queue[0].track_id, TrackRef::tidal(101));
        assert_eq!(
            loaded.queue[0].artist_refs,
            vec![ArtistLink {
                artist: ArtistRef::tidal(7),
                name: "A".into()
            }]
        );
        assert_eq!(loaded.queue[0].album_id, Some(AlbumRef::tidal(8)));
        assert_eq!(
            loaded.queue[0].cover,
            ArtRef::from_legacy_str(COVER),
            "a bare TIDAL image id reads as `tidal:<uuid>`"
        );
        assert_eq!(loaded.queue[1].album_id, None);
        assert_eq!(loaded.current_index, Some(1));
        assert_eq!(loaded.play_source, Some(playlist()));
        assert_eq!(
            loaded.play_from.as_ref().unwrap().track_ids,
            vec![TrackRef::tidal(101), TrackRef::tidal(102)]
        );

        save(&path, &loaded).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["version"], SESSION_VERSION);
        assert_eq!(written["queue"][0]["track_id"], "tidal:101");
        assert_eq!(written["queue"][0]["album_id"], "tidal:8");
        assert_eq!(written["queue"][0]["artist_refs"][0]["ref"], "tidal:7");
        assert_eq!(written["queue"][0]["cover"], format!("tidal:{COVER}"));
        assert_eq!(written["play_source"], format!("tidal:{PLAYLIST}"));
        assert_eq!(written["play_from"]["track_ids"][0], "tidal:101");
        assert_eq!(load(&path), Some(loaded));
        let _ = fs::remove_dir_all(dir);
    }

    /// The exact form 1.0's versioning step writes (`version: 2`, refs for the
    /// queue, a bare playlist UUID and bare `play_from` numbers) loads and is
    /// rewritten canonically.
    #[test]
    fn a_1x_version_2_session_loads_and_takes_refs_for_play_source() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        fs::write(
            &path,
            format!(
                r#"{{"version":2,"queue":[{{"track_id":"tidal:101","title":"T","artist":"A","album":"B","duration_secs":3,"cover":"{COVER}","artist_refs":[{{"ref":"tidal:7","name":"A"}}],"album_id":"tidal:8"}}],"current_index":0,"position_ms":0,"shuffle":false,"repeat":"off","play_source":"{PLAYLIST}","play_from":{{"kind":"playlist","name":"P","route":null,"track_ids":[101]}},"saved_at":1700000000}}"#
            ),
        )
        .unwrap();
        let loaded = load(&path).expect("a 1.x version 2 session must load");
        assert_eq!(loaded.queue[0].track_id, TrackRef::tidal(101));
        assert_eq!(loaded.play_source, Some(playlist()));
        assert_eq!(
            loaded.play_from.as_ref().unwrap().track_ids,
            vec![TrackRef::tidal(101)]
        );
        save(&path, &loaded).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["play_source"], format!("tidal:{PLAYLIST}"));
        assert_eq!(
            written["play_from"]["track_ids"],
            serde_json::json!(["tidal:101"])
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// Ported from `stored_ref`'s tests: a TIDAL item is written exactly as
    /// 1.0 writes it (`tidal:<n>`, `{ ref, name }`), with the cover now a ref.
    #[test]
    fn a_tidal_item_writes_the_v2_ref_form() {
        let uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let stored = SessionItem {
            track_id: TrackRef::tidal(12),
            cover: ArtRef::from_legacy_str(uuid),
            artist_refs: vec![ArtistLink {
                artist: ArtistRef::tidal(56),
                name: "A".into(),
            }],
            album_id: Some(AlbumRef::tidal(34)),
            ..item(1)
        };
        let value = serde_json::to_value(&stored).unwrap();
        assert_eq!(value["track_id"], "tidal:12");
        assert_eq!(value["album_id"], "tidal:34");
        assert_eq!(
            value["artist_refs"],
            serde_json::json!([{ "ref": "tidal:56", "name": "A" }])
        );
        assert_eq!(value["cover"], format!("tidal:{uuid}"));
        assert_eq!(
            serde_json::from_value::<SessionItem>(value).unwrap(),
            stored
        );
    }

    /// Ported from `stored_ref`: files written before 1.0 hold bare numbers and
    /// `{ id, name }` artist links.
    #[test]
    fn session_items_read_the_bare_number_shapes() {
        let legacy = serde_json::json!({
            "track_id": 12,
            "album_id": 34,
            "artist_refs": [{ "id": 56, "name": "A" }],
        });
        let read: SessionItem = serde_json::from_value(legacy).unwrap();
        assert_eq!(read.track_id, TrackRef::tidal(12));
        assert_eq!(read.album_id, Some(AlbumRef::tidal(34)));
        assert_eq!(read.artist_refs[0].artist, ArtistRef::tidal(56));

        let without: SessionItem = serde_json::from_value(serde_json::json!({ "track_id": 12 }))
            .expect("the other fields default");
        assert_eq!((without.album_id, without.artist_refs.len()), (None, 0));
    }

    /// Ported from `stored_ref`, whose reader rejected every non-TIDAL id: a
    /// saved queue may now hold any source, while a structurally broken id
    /// still fails the record.
    #[test]
    fn session_items_accept_any_source_and_reject_broken_ids() {
        let local: SessionItem =
            serde_json::from_value(serde_json::json!({ "track_id": "local:abc" })).unwrap();
        assert_eq!(local.track_id.source(), "local");
        assert_eq!(local.track_id.id(), "abc");

        for bad in [
            serde_json::json!({ "track_id": "not a ref" }),
            serde_json::json!({ "track_id": "tidal:" }),
            serde_json::json!({ "track_id": true }),
            serde_json::json!({ "track_id": null }),
            serde_json::json!({}),
            serde_json::json!({ "track_id": 1, "artist_refs": [{ "name": "A" }] }),
        ] {
            assert!(
                serde_json::from_value::<SessionItem>(bad.clone()).is_err(),
                "{bad} was accepted"
            );
        }
    }

    #[test]
    fn missing_file_is_none() {
        let dir = temp_dir();
        assert_eq!(load(&dir.join("session.json")), None);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: a corrupt file must never reach startup.
    #[test]
    fn malformed_session_is_backed_up_and_ignored() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        fs::write(&path, "not json at all").unwrap();
        assert_eq!(load(&path), None);
        assert!(!path.exists());
        assert!(dir.join("session.json.bak").exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: files written by a future OxiTide must not be trusted.
    #[test]
    fn future_version_is_backed_up_and_ignored() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        fs::write(&path, r#"{"version":99,"queue":[],"current_index":null,"position_ms":0,"shuffle":false,"repeat":"off","play_source":null,"saved_at":0}"#).unwrap();
        assert_eq!(load(&path), None);
        assert!(dir.join("session.json.bak").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clear_removes_the_file_and_tolerates_absence() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        save(&path, &session()).unwrap();
        clear(&path);
        assert!(!path.exists());
        clear(&path); // no panic on a missing file
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unwritable_path_returns_an_error_not_a_panic() {
        let dir = temp_dir();
        let blocker = dir.join("blocked");
        fs::write(&blocker, "file").unwrap();
        let path = blocker.join("session.json");
        assert!(save(&path, &session()).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    fn playback_state(ids: &[u64], current: Option<usize>, position_ms: u64) -> PlaybackState {
        let items: Vec<QueueItem> = ids
            .iter()
            .map(|id| QueueItem {
                track_id: oxitide_core::TrackRef::tidal(*id),
                title: format!("T{id}"),
                artist: "A".into(),
                album: "B".into(),
                duration_secs: 3,
                cover: None,
                artist_refs: Vec::new(),
                album_id: None,
                autoplay: false,
                ordinal: None,
            })
            .collect();
        PlaybackState {
            playing: false,
            buffering: false,
            current: current.and_then(|i| items.get(i).cloned()),
            current_index: current,
            position_ms,
            duration_ms: 3000,
            volume: 1.0,
            volume_fixed: false,
            shuffle: true,
            repeat: RepeatMode::All,
            preferred_quality: Quality::Lossless,
            output_mode: oxitide_audio::output::OutputMode::Shared,
            bit_perfect: false,
            bit_perfect_notice: None,
            dsp_active: false,
            dsp_stages: Vec::new(),
            crossfade_ms: 0,
            last_transition: None,
            queue_rev: ids.len() as u64,
            ended: false,
            queue: std::sync::Arc::new(items),
            stream: None,
            cast: None,
        }
    }

    #[test]
    fn saver_flushes_state_and_position_on_demand() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(
            &[1, 2, 3],
            Some(1),
            1000,
        )));
        saver.record(&EngineEvent::Position {
            position_ms: 4200,
            duration_ms: 3000,
            lead_ms: 0,
        });
        saver.flush_now();
        let session = load(&path).expect("session written");
        assert_eq!(
            session
                .queue
                .iter()
                .map(|i| i.track_id.tidal_id().unwrap())
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(session.current_index, Some(1));
        assert_eq!(session.position_ms, 4200);
        assert!(session.shuffle);
        assert_eq!(session.repeat, RepeatMode::All);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_held_saver_never_writes_over_a_restored_file() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_millis(1));
        saver.hold(true);
        fs::write(&path, "restored").unwrap();
        saver.record(&EngineEvent::State(playback_state(&[1, 2], Some(0), 5)));
        saver.flush_now();
        thread::sleep(Duration::from_millis(250));
        assert_eq!(fs::read_to_string(&path).unwrap(), "restored");
        saver.hold(false);
        saver.flush_now();
        assert_eq!(load(&path).unwrap().queue.len(), 2, "and saves again after");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saver_persists_the_play_source() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        let from = PlayFrom {
            kind: "album".into(),
            name: "Blood Sugar Sex Magik".into(),
            route: None,
            track_ids: vec![TrackRef::tidal(1)],
        };
        saver.set_play_source(Some(playlist()), Some(from.clone()));
        saver.flush_now();
        let saved = load(&path).unwrap();
        assert_eq!(saved.play_source, Some(playlist()));
        assert_eq!(saved.play_from, Some(from));
        let _ = fs::remove_dir_all(dir);
    }

    /// An OxiTide playlist is a play source like a TIDAL one: its `oxitide:` ref is stored
    /// as it is and read back, with the "From …" source naming the playlist (V2-D21).
    #[test]
    fn an_oxitide_playlist_is_a_play_source_that_round_trips() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let own = PlaylistRef::parse("oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90").unwrap();
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        let from = PlayFrom {
            kind: "playlist".into(),
            name: "Road trip".into(),
            route: Some(serde_json::json!({"name": "playlist", "id": own.as_str()})),
            track_ids: vec![TrackRef::tidal(1)],
        };
        saver.set_play_source(Some(own.clone()), Some(from.clone()));
        saver.flush_now();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["play_source"], own.as_str());
        let saved = load(&path).unwrap();
        assert_eq!(saved.play_source, Some(own));
        assert_eq!(saved.play_from, Some(from));
        let _ = fs::remove_dir_all(dir);
    }

    /// clear() removes the persisted file.
    #[test]
    fn saver_clear_removes_the_file() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        saver.flush_now();
        assert!(path.exists());
        saver.clear();
        saver.flush_now();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// Logout parks the latest position, not the last debounced write.
    #[test]
    fn saver_park_flushes_first_and_forgets_the_snapshot() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let parked = dir.join("session.parked.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1, 2], Some(1), 0)));
        saver.flush_now();
        saver.record(&EngineEvent::Position {
            position_ms: 9000,
            duration_ms: 3000,
            lead_ms: 0,
        });
        saver.park(parked.clone(), Some(7));
        assert!(!path.exists());
        let saved = load(&parked).expect("parked");
        assert_eq!(
            (saved.owner, saved.current_index, saved.position_ms),
            (Some(7), Some(1), 9000)
        );
        // A late tick from the old engine must not recreate the live file.
        saver.record(&EngineEvent::Position {
            position_ms: 9500,
            duration_ms: 3000,
            lead_ms: 0,
        });
        saver.flush_now();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saver_debounces_position_updates() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_millis(50));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 100)));
        saver.flush_now();
        saver.record(&EngineEvent::Position {
            position_ms: 9000,
            duration_ms: 3000,
            lead_ms: 0,
        });
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(load(&path).unwrap().position_ms, 9000);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saver_volume_only_states_stay_off_the_write_path() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 100)));
        saver.flush_now();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let mut quiet = playback_state(&[1], Some(0), 100);
        quiet.volume = 0.5;
        saver.record(&EngineEvent::State(quiet));
        std::thread::sleep(Duration::from_millis(300));
        let after = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(
            before, after,
            "a volume-only state must not rewrite the session"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saver_queue_change_is_urgent() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        saver.flush_now();
        assert_eq!(load(&path).unwrap().queue.len(), 1);
        saver.record(&EngineEvent::State(playback_state(&[1, 2], Some(0), 0)));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            load(&path).unwrap().queue.len(),
            2,
            "queue edits must flush promptly"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saver_survives_an_unwritable_path() {
        let dir = temp_dir();
        let blocker = dir.join("blocked");
        fs::write(&blocker, "file").unwrap();
        let path = blocker.join("session.json");
        let saver = SessionSaver::start(path, Duration::from_secs(60));
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        saver.flush_now(); // must log, not panic
        let _ = fs::remove_dir_all(dir);
    }

    fn content(block_explicit: bool, block_ai: bool) -> crate::config::ContentConfig {
        crate::config::ContentConfig {
            block_explicit,
            block_ai,
            ..Default::default()
        }
    }

    fn flagged(id: u64, explicit: Option<bool>, ai: Option<bool>) -> SessionItem {
        SessionItem {
            explicit,
            ai,
            ..item(id)
        }
    }

    #[test]
    fn filter_session_queue_drops_blocked_and_remaps_the_dropped_current() {
        let queue = vec![
            flagged(1, Some(true), None),
            flagged(2, None, Some(true)),
            flagged(3, None, None),
        ];
        // The current item (index 1, track 2) is AI-blocked and must be replaced
        // by the next kept item (track 3), with the position reset.
        let filtered = filter_session_queue(queue, Some(1), 5_000, &content(false, true));
        assert_eq!(
            filtered
                .items
                .iter()
                .map(|item| item.track_id.tidal_id().unwrap())
                .collect::<Vec<_>>(),
            vec![1, 3]
        );
        assert_eq!(filtered.current_index, Some(1));
        assert_eq!(filtered.position_ms, 0);
    }

    #[test]
    fn filter_session_queue_falls_back_to_the_previous_kept_current() {
        let queue = vec![flagged(9, None, None), flagged(2, None, Some(true))];
        let filtered = filter_session_queue(queue, Some(1), 5_000, &content(false, true));
        assert_eq!(
            filtered
                .items
                .iter()
                .map(|item| item.track_id.tidal_id().unwrap())
                .collect::<Vec<_>>(),
            vec![9]
        );
        assert_eq!(filtered.current_index, Some(0));
        assert_eq!(filtered.position_ms, 0);
    }

    #[test]
    fn filter_session_queue_keeps_position_when_the_current_item_survives() {
        let queue = vec![flagged(1, Some(true), None), flagged(2, Some(false), None)];
        let filtered = filter_session_queue(queue, Some(1), 42_000, &content(true, false));
        assert_eq!(
            filtered
                .items
                .iter()
                .map(|item| item.track_id.tidal_id().unwrap())
                .collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(filtered.current_index, Some(0));
        assert_eq!(filtered.position_ms, 42_000);
    }

    #[test]
    fn filter_session_queue_passes_through_when_filters_are_off() {
        let queue = vec![flagged(1, Some(true), Some(true))];
        let filtered = filter_session_queue(queue, Some(0), 1_000, &ContentConfig::default());
        assert_eq!(filtered.items.len(), 1);
        assert_eq!(filtered.current_index, Some(0));
        assert_eq!(filtered.position_ms, 1_000);
    }

    #[test]
    fn session_from_state_captures_cached_flags() {
        let store = crate::track_flags::TrackFlagsStore::start(None);
        store.record_explicit(TrackRef::tidal(3), true);
        let state = playback_state(&[3], Some(0), 0);
        let session = session_from_state(&state, None, None, 100, Some(&store));
        assert_eq!(session.queue[0].explicit, Some(true));
        assert_eq!(session.queue[0].ai, None);
    }

    #[test]
    fn saver_persists_flags_set_after_start() {
        let dir = temp_dir();
        let path = dir.join("session.json");
        let store = std::sync::Arc::new(crate::track_flags::TrackFlagsStore::start(None));
        store.record_explicit(TrackRef::tidal(1), true);
        let saver = SessionSaver::start(path.clone(), Duration::from_secs(60));
        saver.set_flags(store);
        saver.record(&EngineEvent::State(playback_state(&[1], Some(0), 0)));
        saver.flush_now();
        let session = load(&path).expect("session");
        assert_eq!(session.queue[0].explicit, Some(true));
        let _ = fs::remove_dir_all(dir);
    }
}
