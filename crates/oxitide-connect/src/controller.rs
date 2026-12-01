//! The cast controller: one task on the cast's own runtime that owns the
//! device session and turns the engine's renderer calls into device
//! commands, and the device's messages into the engine's reports.
//!
//! - Trait calls arrive on an unbounded channel (`Cmd`), in the engine's
//!   order. Commands go to the session at once, in that order
//!   (`Session::dispatch` queues them synchronously); their results come
//!   back as futures the loop polls, so no command waits on another.
//! - Until the device has a queue, and while a `select` waits for the mirror
//!   to write its item, later transport commands wait behind it (`held`), so
//!   the device sees them in the engine's order.
//! - The mirror ([`crate::mirror`]) runs as its own task; the controller
//!   tells it about revisions and focus, and loads or refreshes the device
//!   when it says so.
//! - Token upkeep (§5.5), the 3 s play fallback (TC-D13), the "didn't
//!   respond" throttle and the server-error retry (§5.7), and the browse
//!   after a lost socket (TC-D13) are timers and futures of this loop.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::BoxFuture;
use futures_util::stream::FuturesUnordered;
use futures_util::StreamExt;
use oxitide_audio::queue::RepeatMode as EngineRepeat;
use oxitide_audio::render::{Handback, RenderItem, RenderQueue, RenderReport, ReportSender};
use oxitide_core::Quality;
use oxitide_tidal::connect_queue::{ConnectQueues, RepeatMode};
use oxitide_tidal::TidalClient;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};

use crate::error::{Error, Result};
use crate::messages::{self, DeviceMessage, Load, MediaInfo, PlayerState, ServerAuth};
use crate::mirror::{delete_queue, describe, Failure, MirrorCommand, MirrorEvent, View};
use crate::observe::{
    CastNote, CastOptions, CastPhase, CastSnapshot, EndReason, LeftQueue, ServerErrorKind,
};
use crate::session::{Credentials, Events, GoneReason, Session, SessionEvent, Started, Target};

/// How long after `updateServerInfo` the device's next state is waited for.
const TOKEN_NOTE_WAIT: Duration = Duration::from_secs(10);
/// A transient refresh failure is tried again after this.
const REFRESH_RETRY: Duration = Duration::from_secs(60);
/// Errors this close to the retry are the same burst.
const SERVER_ERROR_BURST: Duration = Duration::from_secs(1);
/// A repeated `notifyMediaChanged` for the same item counts as a new start
/// only after the device played this much of it (the WiiM sends each one
/// twice, with and without `customData`).
const REPLAY_AFTER_MS: u64 = 2_000;
/// The device is "near the end" of an item this close to its duration.
const NEAR_END_MS: u64 = 3_000;

pub(crate) fn repeat_of(mode: EngineRepeat) -> RepeatMode {
    match mode {
        EngineRepeat::Off => RepeatMode::Off,
        EngineRepeat::All => RepeatMode::All,
        EngineRepeat::One => RepeatMode::One,
    }
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Where reports go: the engine's channel, or (this crate's tests) a plain
/// one the test reads.
#[derive(Clone)]
pub(crate) enum Reports {
    Engine(ReportSender),
    #[cfg(test)]
    Test(std::sync::mpsc::Sender<RenderReport>),
}

impl Reports {
    fn send(&self, report: RenderReport) {
        match self {
            Reports::Engine(sender) => {
                let _ = sender.send(report);
            }
            #[cfg(test)]
            Reports::Test(sender) => {
                let _ = sender.send(report);
            }
        }
    }
}

/// The renderer's calls, in the engine's order.
pub(crate) enum Cmd {
    Load {
        queue: RenderQueue,
        start: usize,
        position_ms: u64,
        play: bool,
    },
    Play,
    Pause,
    Seek(u64),
    Select(RenderItem),
    Volume(f32),
    Repeat(EngineRepeat),
    Queue(RenderQueue),
    /// The streaming quality changed: the device gets it with
    /// `updateServerInfo` (from its next track).
    Quality(Quality),
    Stop {
        keep_playing: bool,
        done: oneshot::Sender<()>,
    },
    EndNow {
        budget: Duration,
        reply: std::sync::mpsc::Sender<Vec<LeftQueue>>,
    },
}

/// Where the device was last seen: what `stop` hands back at once.
#[derive(Default)]
pub(crate) struct DeviceState {
    pub item: Option<RenderItem>,
    pub cloud_item: Option<String>,
    pub progress_ms: u64,
    pub at: Option<Instant>,
    pub playing: bool,
}

impl DeviceState {
    pub(crate) fn handback(&self) -> Option<Handback> {
        let item = self.item.clone()?;
        let extra = match (self.playing, self.at) {
            (true, Some(at)) => at.elapsed().as_millis() as u64,
            _ => 0,
        };
        Some(Handback {
            item,
            progress_ms: self.progress_ms + extra,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Fresh,
    Reattach,
}

/// What a dispatched command was, for its result.
#[derive(Debug)]
enum Kind {
    Transport,
    Volume,
    /// `selectQueueItem`: `retry` when it is the one retry after a `1003`,
    /// `syncing` when a load or refresh was still unanswered as it went out.
    Select {
        item: RenderItem,
        retry: bool,
        syncing: bool,
    },
    /// A `loadCloudQueue` (its sync's id).
    Load(u64),
    ServerInfo,
    /// A `refreshQueue` (its sync's id).
    Refresh(u64),
}

/// The code the bench receiver refuses a `selectQueueItem` with while its copy
/// of the queue lacks the item, and a `refreshQueue` whose queue lacks the item
/// it plays (2026-12-01; undocumented, the receiver spike's open questions).
const UNKNOWN_ITEM: i64 = 1003;

/// A `loadCloudQueue` or `refreshQueue` the device has not been seen to take
/// yet: by its result, or by a sign that it has the queue (a
/// `notifyQueueChanged` / `notifyQueueItemsChanged` naming it, a
/// `notifyMediaChanged` for one of its new items). The bench receiver takes
/// the queue and sometimes never answers (2026-12-01).
struct Sync {
    id: u64,
    load: bool,
    queue_id: String,
    /// The cloud items the device holds once it took it.
    items: HashSet<String>,
    /// Those it did not hold before.
    fresh: HashSet<String>,
}

enum Done {
    Command { kind: Kind, result: Result<()> },
    Refreshed(std::result::Result<bool, oxitide_tidal::Error>),
    Relocated(Result<(Session, Started, Events)>),
    Deleted { queue: LeftQueue, ok: bool },
}

/// Everything a controller starts with.
pub(crate) struct Parts {
    pub target: Target,
    pub client: TidalClient,
    pub quality: Quality,
    pub options: CastOptions,
    pub session: Session,
    pub started: Started,
    pub events: Events,
    /// Session events read before the controller ran (a reattach's).
    pub backlog: Vec<SessionEvent>,
    pub mode: Mode,
    pub reports: Reports,
    pub view: Arc<Mutex<View>>,
    pub device: Arc<Mutex<DeviceState>>,
    pub phase: watch::Sender<CastPhase>,
    pub snapshot: watch::Sender<CastSnapshot>,
    pub notes: mpsc::UnboundedSender<CastNote>,
    pub commands: mpsc::UnboundedReceiver<Cmd>,
    pub tokens: watch::Receiver<u64>,
    pub mirror: (mpsc::UnboundedSender<MirrorCommand>, JoinHandle<()>),
    pub mirror_events: mpsc::UnboundedReceiver<MirrorEvent>,
}

pub(crate) struct Controller {
    target: Target,
    client: TidalClient,
    queues: ConnectQueues,
    quality: Quality,
    options: CastOptions,
    session: Option<Session>,
    events: Option<Events>,
    backlog: VecDeque<SessionEvent>,
    commands: mpsc::UnboundedReceiver<Cmd>,
    mirror: mpsc::UnboundedSender<MirrorCommand>,
    mirror_task: JoinHandle<()>,
    mirror_events: mpsc::UnboundedReceiver<MirrorEvent>,
    view: Arc<Mutex<View>>,
    device: Arc<Mutex<DeviceState>>,
    reports: Reports,
    phase: watch::Sender<CastPhase>,
    snapshot: watch::Sender<CastSnapshot>,
    notes: mpsc::UnboundedSender<CastNote>,
    tokens: Option<watch::Receiver<u64>>,
    inflight: FuturesUnordered<BoxFuture<'static, Done>>,

    mode: Mode,
    /// The device has (or is loading) the queue: commands go out.
    loaded: bool,
    /// Device reports reach the engine (after the load, or the adoption).
    live: bool,
    held: VecDeque<Cmd>,
    held_since: Option<Instant>,
    /// Loads and refreshes not taken yet, oldest first. While there are any,
    /// a select waits unless the device already holds its item.
    syncs: VecDeque<Sync>,
    next_sync: u64,
    /// The newest sync the device took (a load or refresh with no answer
    /// up to it is not a failure).
    synced_through: u64,
    /// The cloud items the device holds, as of the last sync it took.
    device_items: HashSet<String>,
    /// Loads and refreshes the device answered before their queue notice
    /// came: their queue, and how many. Such a notice may still be on its
    /// way (the fake's came after the result on Linux), and is then the
    /// answered sync's, not a sign that the device took a later one of the
    /// same queue: the device sent it before it read that one. Each such
    /// notice pays one; a new queue or a new socket starts again.
    owed_notices: Option<(String, u32)>,
    /// A select refused with `1003` while the queue synced: sent once more
    /// when the syncs are done.
    select_retry: Option<RenderItem>,
    /// The level last sent, while the device is not known to be elsewhere.
    volume: Option<f32>,
    want_playing: bool,
    repeat: RepeatMode,
    load_position: u64,
    engine_current: Option<RenderItem>,

    last_state: Option<PlayerState>,
    last_status: Option<(PlayerState, Option<u64>, Option<u64>)>,
    last_media: Option<MediaInfo>,
    /// The item last reported as `Current`, and whether it may be reported
    /// again (a replay).
    reported_item: Option<String>,
    replay_armed: bool,
    near_end: bool,
    ended_sent: bool,
    unknown_item: Option<MediaInfo>,

    play_fallback_at: Option<Instant>,
    refresh_at: Option<Instant>,
    last_refresh: Option<Instant>,
    token_note_until: Option<Instant>,
    not_responding_at: Option<Instant>,
    server_retry_at: Option<Instant>,
    reconnects_of: u32,
    reconnect_attempt: u32,
    retiring: Vec<LeftQueue>,
    /// A new token that has not reached the device yet.
    token_stale: bool,
    /// The `suspended` key of the device's `notifySessionEnded` (for the
    /// cast log's `DeviceEnded` note).
    ended_suspended: Option<bool>,

    /// A fatal end: nothing more goes to the device until the app stops.
    dead: bool,
    finished: bool,
}

async fn next_event(events: &mut Option<Events>) -> Option<SessionEvent> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

async fn token_changed(tokens: &mut Option<watch::Receiver<u64>>) -> bool {
    match tokens {
        Some(tokens) => tokens.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

/// The user id and the access token for the device (TC-D2: never the
/// refresh token).
pub(crate) fn credentials(client: &TidalClient, quality: Quality) -> Result<Credentials> {
    let token = client.access_token().ok_or(Error::SignedOut)?;
    Ok(Credentials {
        user_id: client.session().user_id.to_string(),
        auth: ServerAuth {
            access_token: token.expose().to_string(),
            quality,
        },
    })
}

impl Controller {
    pub(crate) fn new(parts: Parts) -> Self {
        let reconnects_of = parts.options.session.timing.reconnect_backoff.len() as u32;
        let mut controller = Self {
            queues: parts.client.connect_queues(),
            target: parts.target,
            client: parts.client,
            quality: parts.quality,
            options: parts.options,
            session: Some(parts.session),
            events: Some(parts.events),
            backlog: parts.backlog.into(),
            commands: parts.commands,
            mirror: parts.mirror.0,
            mirror_task: parts.mirror.1,
            mirror_events: parts.mirror_events,
            view: parts.view,
            device: parts.device,
            reports: parts.reports,
            phase: parts.phase,
            snapshot: parts.snapshot,
            notes: parts.notes,
            tokens: Some(parts.tokens),
            inflight: FuturesUnordered::new(),
            mode: parts.mode,
            loaded: false,
            live: false,
            held: VecDeque::new(),
            held_since: None,
            syncs: VecDeque::new(),
            next_sync: 0,
            synced_through: 0,
            device_items: HashSet::new(),
            owed_notices: None,
            select_retry: None,
            volume: None,
            want_playing: false,
            repeat: RepeatMode::Off,
            load_position: 0,
            engine_current: None,
            last_state: None,
            last_status: None,
            last_media: None,
            reported_item: None,
            replay_armed: false,
            near_end: false,
            ended_sent: false,
            unknown_item: None,
            play_fallback_at: None,
            refresh_at: None,
            last_refresh: Some(Instant::now()),
            token_note_until: None,
            not_responding_at: None,
            server_retry_at: None,
            reconnects_of,
            reconnect_attempt: 0,
            retiring: Vec::new(),
            token_stale: false,
            ended_suspended: None,
            dead: false,
            finished: false,
        };
        let _ = parts.started;
        controller.schedule_refresh();
        controller
    }

    fn name(&self) -> &str {
        &self.target.name
    }

    fn note(&self, note: CastNote) {
        let _ = self.notes.send(note);
    }

    fn report(&self, report: RenderReport) {
        self.reports.send(report);
    }

    fn set_phase(&self, phase: CastPhase) {
        let ended = matches!(*self.phase.borrow(), CastPhase::Ended(_));
        if !ended {
            self.phase.send_replace(phase);
        }
    }

    fn update_snapshot(&self) {
        let Some(session) = &self.session else {
            return;
        };
        let session_id = session.session_id();
        let (queue_id, etag, rev) = {
            let view = self.view.lock().unwrap();
            (view.queue_id.clone(), view.etag.clone(), view.rev)
        };
        self.snapshot.send_if_modified(|snapshot| {
            let next = CastSnapshot {
                device_id: self.target.id.clone(),
                device_name: self.target.name.clone(),
                session_id,
                queue_id,
                etag,
                queue_rev: rev.unwrap_or(snapshot.queue_rev),
            };
            let changed = *snapshot != next;
            *snapshot = next;
            changed
        });
    }

    pub(crate) async fn run(mut self) {
        while let Some(event) = self.backlog.pop_front() {
            self.on_session(event);
        }
        self.update_snapshot();
        while !self.finished {
            let deadline = self.next_deadline();
            tokio::select! {
                command = self.commands.recv() => match command {
                    // The renderer was dropped without `stop`: drop the
                    // socket, leaving the device as it is.
                    None => break,
                    Some(command) => self.on_command(command).await,
                },
                event = next_event(&mut self.events) => match event {
                    Some(event) => self.on_session(event),
                    None => self.events = None,
                },
                Some(event) = self.mirror_events.recv() => self.on_mirror(event),
                Some(done) = self.inflight.next(), if !self.inflight.is_empty() => self.on_done(done),
                changed = token_changed(&mut self.tokens) => {
                    if changed {
                        self.on_token_change();
                    } else {
                        self.tokens = None;
                    }
                }
                _ = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => self.on_timer(),
            }
        }
        self.mirror_task.abort();
    }

    fn next_deadline(&self) -> Option<Instant> {
        let held = self
            .held_since
            .filter(|_| self.unwritten_select_waits())
            .map(|at| at + self.options.select_wait);
        [
            self.play_fallback_at,
            self.refresh_at,
            self.token_note_until,
            held,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    // ---- commands from the engine ----

    async fn on_command(&mut self, command: Cmd) {
        match command {
            Cmd::Stop { keep_playing, done } => self.stop(keep_playing, done),
            Cmd::EndNow { budget, reply } => {
                let left = self.end_now(budget).await;
                let _ = reply.send(left);
            }
            _ if self.dead => {}
            Cmd::Quality(quality) => {
                if quality != self.quality {
                    self.quality = quality;
                    // Reconnects and re-loads use it too; a socket that is
                    // down gets it on rejoin (`token_stale`).
                    self.send_server_info();
                }
            }
            Cmd::Load {
                queue,
                start,
                position_ms,
                play,
            } => self.load(queue, start, position_ms, play),
            Cmd::Queue(queue) => {
                self.engine_current = queue.current.and_then(|i| queue.item(i));
                let _ = self.mirror.send(MirrorCommand::Revision(queue));
            }
            Cmd::Select(item) => {
                self.engine_current = Some(item.clone());
                let _ = self.mirror.send(MirrorCommand::Focus(item.clone()));
                self.hold_or_send(Cmd::Select(item));
            }
            Cmd::Repeat(mode) => {
                self.repeat = repeat_of(mode);
                self.view.lock().unwrap().repeat = self.repeat;
                // Until the device has a queue, the load carries it.
                if self.loaded {
                    self.hold_or_send(Cmd::Repeat(mode));
                }
            }
            other => self.hold_or_send(other),
        }
    }

    fn load(&mut self, queue: RenderQueue, start: usize, position_ms: u64, play: bool) {
        self.engine_current = queue.item(start);
        match self.mode {
            Mode::Fresh => {
                let local = queue.items.len() - queue.castable().count();
                if local > 0 {
                    self.note(CastNote::LocalSkipped { count: local });
                }
                self.want_playing = play;
                self.load_position = position_ms;
                self.set_phase(CastPhase::Loading);
                let _ = self.mirror.send(MirrorCommand::Load { queue, start });
            }
            Mode::Reattach => {
                // The device keeps its queue: no new one, no load. The map
                // is built from the cloud copy, then the engine follows the
                // device (TC-D11).
                self.loaded = true;
                let device_item = self.last_media.as_ref().map(|m| m.item_id.clone());
                let _ = self
                    .mirror
                    .send(MirrorCommand::Adopt { queue, device_item });
            }
        }
    }

    fn hold_or_send(&mut self, command: Cmd) {
        if !self.loaded || !self.held.is_empty() {
            self.hold(command);
            return;
        }
        if let Cmd::Select(item) = &command {
            if self.select_ready(item).is_none() {
                self.hold(command);
                return;
            }
        }
        self.send(command);
    }

    /// Whether the held select first in line names an item the mirror has
    /// not written yet (it waits at most `select_wait` for that; one that
    /// only waits for the device to take the queue waits for the sync).
    fn unwritten_select_waits(&self) -> bool {
        matches!(self.held.front(), Some(Cmd::Select(item)) if self.select_media(item).is_none())
    }

    fn hold(&mut self, command: Cmd) {
        if self.held.is_empty() {
            self.held_since = Some(Instant::now());
        }
        self.held.push_back(command);
    }

    /// Sends what waited, in order, up to a select whose item is not
    /// written yet, or not on the device yet.
    fn flush_held(&mut self) {
        if !self.loaded || self.dead {
            return;
        }
        while let Some(command) = self.held.front() {
            if let Cmd::Select(item) = command {
                if self.select_ready(item).is_none() {
                    return;
                }
            }
            let command = self.held.pop_front().expect("front exists");
            self.held_since = Some(Instant::now());
            self.send(command);
        }
        self.held_since = None;
    }

    fn select_media(&self, item: &RenderItem) -> Option<MediaInfo> {
        self.view
            .lock()
            .unwrap()
            .for_engine(item)
            .map(|e| e.media())
    }

    /// The select's item once the device can be told to play it: written,
    /// and, while a load or refresh is not taken yet, already on the device
    /// (else the bench receiver refuses it, `1003`).
    fn select_ready(&self, item: &RenderItem) -> Option<MediaInfo> {
        let media = self.select_media(item)?;
        let waits = !self.syncs.is_empty() && !self.device_items.contains(&media.item_id);
        (!waits).then_some(media)
    }

    // ---- syncs: loads and refreshes the device has to take ----

    /// A load or refresh of `queue_id` goes out now: what the device will
    /// hold once it took it.
    fn start_sync(&mut self, load: bool, queue_id: &str) -> u64 {
        self.next_sync += 1;
        let items: HashSet<String> = self
            .view
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.id.clone())
            .collect();
        let before = self.syncs.back().map_or(&self.device_items, |s| &s.items);
        let fresh = items.difference(before).cloned().collect();
        self.syncs.push_back(Sync {
            id: self.next_sync,
            load,
            queue_id: queue_id.to_string(),
            items,
            fresh,
        });
        self.next_sync
    }

    /// The device took sync `id` (and every one before it: it handles them
    /// in order).
    fn took(&mut self, id: u64) {
        let mut loaded = false;
        while self.syncs.front().is_some_and(|s| s.id <= id) {
            let sync = self.syncs.pop_front().expect("front exists");
            loaded |= sync.load;
            self.device_items = sync.items;
        }
        self.synced_through = self.synced_through.max(id);
        if loaded {
            self.set_phase(CastPhase::Casting);
        }
        self.after_sync();
    }

    /// Sync `id` failed or will never be answered: nothing waits for it.
    fn dropped(&mut self, id: u64) {
        while self.syncs.front().is_some_and(|s| s.id <= id) {
            self.syncs.pop_front();
        }
        self.after_sync();
    }

    /// A select refused while the queue synced goes again once the syncs
    /// are done (if the engine still wants that item), then what waited.
    fn after_sync(&mut self) {
        if self.dead {
            return;
        }
        if self.syncs.is_empty() {
            if let Some(item) = self.select_retry.take() {
                let wanted = self
                    .engine_current
                    .as_ref()
                    .and_then(|current| self.select_media(current))
                    .map(|m| m.item_id);
                let media = self.select_media(&item);
                if let Some(media) = media.filter(|m| Some(&m.item_id) == wanted.as_ref()) {
                    tracing::info!(
                        device = self.name(),
                        "connect: selecting the refused item again"
                    );
                    self.send_select(item, media, true);
                }
            }
        }
        self.flush_held();
    }

    /// A device message that shows it took a sync without answering it: a
    /// queue notice naming the sync's queue, or a new item playing.
    fn sync_sign(&mut self, message: &DeviceMessage) {
        let took = match message {
            DeviceMessage::QueueChanged(info) | DeviceMessage::QueueItemsChanged(info) => {
                let Some(queue_id) = info.queue_id.as_deref() else {
                    return;
                };
                // The late notice of a sync answered already.
                if let Some((owed_queue, count)) = &mut self.owed_notices {
                    if owed_queue == queue_id {
                        *count -= 1;
                        if *count == 0 {
                            self.owed_notices = None;
                        }
                        return;
                    }
                }
                self.syncs
                    .iter()
                    .find(|s| s.queue_id == queue_id)
                    .map(|s| s.id)
            }
            DeviceMessage::MediaChanged(media) => self
                .syncs
                .iter()
                .rev()
                .find(|s| s.fresh.contains(&media.item_id))
                .map(|s| s.id),
            _ => None,
        };
        if let Some(id) = took {
            self.took(id);
        }
    }

    fn dispatch(
        &mut self,
        kind: Kind,
        send: impl FnOnce(&Session) -> BoxFuture<'static, Result<()>>,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let pending = send(session);
        self.inflight.push(Box::pin(async move {
            Done::Command {
                kind,
                result: pending.await,
            }
        }));
    }

    fn send(&mut self, command: Cmd) {
        match command {
            Cmd::Play => {
                self.want_playing = true;
                self.ended_sent = false;
                self.dispatch(Kind::Transport, |s| s.dispatch(messages::play()));
            }
            Cmd::Pause => {
                self.want_playing = false;
                self.play_fallback_at = None;
                self.dispatch(Kind::Transport, |s| s.dispatch(messages::pause()));
            }
            Cmd::Seek(ms) => {
                self.near_end = false;
                self.dispatch(Kind::Transport, |s| s.dispatch(messages::seek(ms)));
            }
            Cmd::Volume(level) => {
                // The desktop's slider repeats its last level on release
                // (the persisting call): the device has it already.
                if self.volume == Some(level) {
                    return;
                }
                self.volume = Some(level);
                // Never waited for: the WiiM applies the level but does not
                // report it (probe 2, P3). The engine already shows it.
                self.dispatch(Kind::Volume, |s| s.dispatch(messages::set_volume(level)));
            }
            Cmd::Repeat(mode) => {
                let mode = repeat_of(mode);
                self.dispatch(Kind::Transport, |s| {
                    s.dispatch(messages::set_repeat_mode(mode))
                });
            }
            Cmd::Select(item) => {
                let Some(media) = self.select_media(&item) else {
                    return;
                };
                self.send_select(item, media, false);
            }
            Cmd::Load { .. }
            | Cmd::Queue(_)
            | Cmd::Quality(_)
            | Cmd::Stop { .. }
            | Cmd::EndNow { .. } => {}
        }
    }

    fn send_select(&mut self, item: RenderItem, media: MediaInfo, retry: bool) {
        self.want_playing = true;
        self.ended_sent = false;
        self.near_end = false;
        // The device restarts the item (P2) and says so: let that
        // `notifyMediaChanged` through even for the same item.
        self.replay_armed = true;
        let kind = Kind::Select {
            item,
            retry,
            syncing: !self.syncs.is_empty(),
        };
        self.dispatch(kind, move |s| {
            s.dispatch(messages::select_queue_item(&media))
        });
    }

    // ---- the mirror ----

    fn on_mirror(&mut self, event: MirrorEvent) {
        if self.dead {
            return;
        }
        match event {
            MirrorEvent::Created {
                queue_id,
                current,
                item,
                retired,
            } => {
                // A select of the item the load starts at is the load itself
                // (a new album): sent after it, the device would refuse it
                // while it still reads the new queue (the bench's 1003).
                let absorbed = matches!(
                    self.held.front(),
                    Some(Cmd::Select(selected))
                        if self.select_media(selected).is_some_and(|m| m.item_id == current.item_id)
                );
                if absorbed {
                    self.held.pop_front();
                    self.held_since = (!self.held.is_empty()).then(Instant::now);
                    // What the select would have done: play it from its start.
                    self.want_playing = true;
                }
                let position = match &retired {
                    _ if absorbed => 0,
                    None => self.load_position,
                    Some(_) => self.progress_on(&item),
                };
                self.send_load(queue_id, current, Some(item), position);
                self.live = true;
                if let Some((queue_id, etag)) = retired {
                    self.retire(LeftQueue { queue_id, etag });
                }
                self.update_snapshot();
                self.flush_held();
            }
            MirrorEvent::Adopted => {
                // The device plays the cloud queue as it was read.
                self.device_items = self
                    .view
                    .lock()
                    .unwrap()
                    .entries
                    .iter()
                    .map(|e| e.id.clone())
                    .collect();
                self.live = true;
                self.set_phase(CastPhase::Casting);
                if let Some(media) = self.last_media.clone() {
                    self.reported_item = None;
                    self.on_media(media);
                }
                if let Some((state, progress, duration)) = self.last_status {
                    self.on_status(state, progress, duration);
                }
                self.flush_held();
            }
            MirrorEvent::Applied { changed } => {
                let queue_id = self.view.lock().unwrap().queue_id.clone();
                if let Some(queue_id) = queue_id.filter(|_| changed && self.loaded) {
                    let sync = self.start_sync(false, &queue_id);
                    self.dispatch(Kind::Refresh(sync), move |s| {
                        s.dispatch(messages::refresh_queue(&queue_id))
                    });
                }
                self.update_snapshot();
                self.follow_removed_current();
                self.flush_held();
            }
            MirrorEvent::Resynced => {
                if let Some(media) = self.unknown_item.take() {
                    self.on_media_resolved(media, true);
                }
                self.flush_held();
            }
            MirrorEvent::Failed(failure) => self.fatal(match failure {
                Failure::LoadFailed => EndReason::LoadFailed,
                Failure::ConnectChanged => EndReason::ConnectChanged,
                Failure::SignedOut => EndReason::SignedOut,
            }),
        }
    }

    /// The device's progress on `item` if it is there now, else 0.
    fn progress_on(&self, item: &RenderItem) -> u64 {
        let device = self.device.lock().unwrap();
        match &device.item {
            Some(on) if on.track_id == item.track_id => {
                device.handback().map_or(0, |h| h.progress_ms)
            }
            _ => 0,
        }
    }

    /// `loadCloudQueue` at `current` (the engine's `item`). The device's own
    /// `notifyMediaChanged` for it is not passed on: the engine is already
    /// there, and under repeat one a `Current` for its own index would read
    /// as a replay.
    fn send_load(
        &mut self,
        queue_id: String,
        current: MediaInfo,
        item: Option<RenderItem>,
        position_ms: u64,
    ) {
        {
            let mut device = self.device.lock().unwrap();
            device.cloud_item = Some(current.item_id.clone());
            if item.is_some() {
                device.item = item;
            }
            device.progress_ms = position_ms;
            device.at = Some(Instant::now());
        }
        self.reported_item = Some(current.item_id.clone());
        self.replay_armed = false;
        let sync = self.start_sync(true, &queue_id);
        let load = Load {
            queue_id,
            current,
            position_ms,
            autoplay: self.want_playing,
            repeat: self.repeat,
        };
        self.loaded = true;
        self.near_end = false;
        self.ended_sent = false;
        self.dispatch(Kind::Load(sync), move |s| s.dispatch_load(&load));
        self.play_fallback_at = self
            .want_playing
            .then(|| Instant::now() + self.options.play_fallback);
    }

    /// Re-load the device at its item and progress on the current queue (a
    /// reconnect that did not rejoin, the server-error retry).
    fn reload(&mut self) {
        let (queue_id, entry) = {
            let view = self.view.lock().unwrap();
            let device = self.device.lock().unwrap();
            let entry = device
                .cloud_item
                .as_deref()
                .and_then(|id| view.by_id(id))
                .or_else(|| {
                    self.engine_current
                        .as_ref()
                        .and_then(|i| view.for_engine(i))
                })
                .or(view.entries.first())
                .cloned();
            (view.queue_id.clone(), entry)
        };
        let (Some(queue_id), Some(entry)) = (queue_id, entry) else {
            return;
        };
        let position = entry.engine.as_ref().map_or(0, |i| self.progress_on(i));
        let item = entry.engine.clone();
        self.send_load(queue_id, entry.media(), item, position);
    }

    /// A queue edit removed the device's item: play the engine's current
    /// one, as the engine already shows it (the device's own behaviour for
    /// a removed current item is unknown).
    fn follow_removed_current(&mut self) {
        if !self.live {
            return;
        }
        let Some(cloud_item) = self.device.lock().unwrap().cloud_item.clone() else {
            return;
        };
        if self.view.lock().unwrap().by_id(&cloud_item).is_some() {
            return;
        }
        // The engine's own select (a new play) is on its way: one is enough
        // (the bench restarted the item for each).
        if self.held.iter().any(|c| matches!(c, Cmd::Select(_))) {
            return;
        }
        let Some(item) = self.engine_current.clone() else {
            return;
        };
        if self.select_media(&item).is_none() {
            return;
        }
        let playing = self.want_playing;
        self.device.lock().unwrap().cloud_item = None;
        self.hold_or_send(Cmd::Select(item));
        if !playing {
            self.hold_or_send(Cmd::Pause);
        }
    }

    fn retire(&mut self, queue: LeftQueue) {
        self.retiring.push(queue.clone());
        let queues = self.queues.clone();
        let wait = self.options.retire_after;
        self.inflight.push(Box::pin(async move {
            tokio::time::sleep(wait).await;
            let ok = match delete_queue(&queues, &queue.queue_id, queue.etag.as_ref()).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::info!(
                        error = describe(&e),
                        "connect: could not delete the old cloud queue"
                    );
                    false
                }
            };
            Done::Deleted { queue, ok }
        }));
    }

    // ---- the session ----

    fn on_session(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::Message(message) => self.on_message(message),
            SessionEvent::Reconnecting { attempt, of } => {
                if self.dead {
                    return;
                }
                if attempt == 1 {
                    self.note(CastNote::SocketLost);
                } else {
                    self.note(CastNote::Reconnect {
                        attempt: attempt - 1,
                        ok: false,
                        joined: false,
                    });
                }
                self.reconnect_attempt = attempt;
                self.set_phase(CastPhase::Reconnecting {
                    attempt,
                    of: of + 1,
                });
            }
            SessionEvent::Reconnected { started } => {
                self.note(CastNote::Reconnect {
                    attempt: self.reconnect_attempt,
                    ok: true,
                    joined: started.joined,
                });
                self.rejoined(started.joined);
            }
            SessionEvent::Gone(GoneReason::Lost) => {
                if self.dead {
                    return;
                }
                self.note(CastNote::Reconnect {
                    attempt: self.reconnects_of,
                    ok: false,
                    joined: false,
                });
                self.relocate();
            }
            SessionEvent::Gone(GoneReason::CertificateRejected) => {
                self.session = None;
                self.fatal(EndReason::CertificateRejected);
            }
            SessionEvent::Ended => {
                self.session = None;
                if !self.dead {
                    // Before the phase moves, so the app logs it with the end.
                    let suspended = self.ended_suspended.take();
                    self.note(CastNote::DeviceEnded { suspended });
                }
                self.fatal(EndReason::DeviceEnded);
            }
        }
    }

    fn rejoined(&mut self, joined: bool) {
        self.reconnect_attempt = 0;
        // What the old socket still owed died with it.
        self.owed_notices = None;
        if self.dead {
            return;
        }
        if !joined {
            // A device that started afresh may not keep its level.
            self.volume = None;
        }
        self.set_phase(if self.loaded || self.mode == Mode::Reattach {
            CastPhase::Casting
        } else {
            CastPhase::Loading
        });
        self.update_snapshot();
        if self.token_stale {
            // Also before a re-load, which carries the session's token.
            self.send_server_info();
        }
        if !joined && self.loaded {
            // The device started afresh: it needs the queue again.
            self.reload();
        }
    }

    /// TC-D13 after the session's own reconnects: one browse for the
    /// device's id (its address may have changed), one more connect.
    fn relocate(&mut self) {
        self.session = None;
        let attempt = self.reconnects_of + 1;
        self.reconnect_attempt = attempt;
        self.set_phase(CastPhase::Reconnecting {
            attempt,
            of: attempt,
        });
        let mut target = self.target.clone();
        let locator = self.options.locator.clone();
        let wait = self.options.relocate_for;
        let options = self.options.session.clone();
        let credentials = credentials(&self.client, self.quality);
        self.inflight.push(Box::pin(async move {
            let credentials = match credentials {
                Ok(c) => c,
                Err(e) => return Done::Relocated(Err(e)),
            };
            if let Some(id) = target.id.clone() {
                match locator.locate(id, wait).await {
                    Some(addr) => target.addr = addr,
                    None => return Done::Relocated(Err(Error::Disconnected)),
                }
            }
            Done::Relocated(Session::connect(target, credentials, options).await)
        }));
    }

    fn on_message(&mut self, message: DeviceMessage) {
        // Also with no sync pending: an owed notice is paid either way.
        if (!self.syncs.is_empty() || self.owed_notices.is_some()) && !self.dead {
            self.sync_sign(&message);
        }
        match message {
            DeviceMessage::PlayerStatus {
                state,
                progress_ms,
                duration_ms,
            } => {
                self.last_status = Some((state, progress_ms, duration_ms));
                if self.live && !self.dead {
                    self.on_status(state, progress_ms, duration_ms);
                }
            }
            DeviceMessage::MediaChanged(media) => {
                if media.item_id.is_empty() {
                    return;
                }
                self.last_media = Some(media.clone());
                if self.live && !self.dead {
                    self.on_media(media);
                }
            }
            DeviceMessage::DeviceStatus { level, mute } => {
                if let Some(level) = level {
                    // Another level than ours (the device's own knob, or a
                    // late echo of an older one): the next level goes out.
                    if self.volume != Some(level) {
                        self.volume = None;
                    }
                    self.note(CastNote::VolumeReported { level, mute });
                    if !self.dead {
                        self.report(RenderReport::Volume(level));
                    }
                }
            }
            DeviceMessage::ContentServerError(error) => {
                self.on_server_error(ServerErrorKind::Content, error)
            }
            DeviceMessage::QueueServerError(error) => {
                self.on_server_error(ServerErrorKind::Queue, error)
            }
            DeviceMessage::SessionEnded { suspended } => {
                tracing::info!(
                    device = self.name(),
                    ?suspended,
                    "connect: the device ended the session"
                );
                self.ended_suspended = suspended;
            }
            DeviceMessage::QueueChanged(_)
            | DeviceMessage::QueueItemsChanged(_)
            | DeviceMessage::RequestResult { .. }
            | DeviceMessage::SessionStarted { .. } => {}
        }
    }

    fn on_status(
        &mut self,
        state: PlayerState,
        progress_ms: Option<u64>,
        duration_ms: Option<u64>,
    ) {
        if self.last_state != Some(state) {
            let last_item = {
                let device = self.device.lock().unwrap();
                let view = self.view.lock().unwrap();
                device
                    .cloud_item
                    .as_deref()
                    .is_some_and(|id| view.is_last(id))
            };
            // What a device says at the end of the queue is unseen (the
            // brief): every state change is logged, without ids.
            tracing::info!(
                device = self.name(),
                ?state,
                last_item,
                "connect: device state"
            );
        }
        if self.token_note_until.take().is_some() {
            self.note(CastNote::TokenRenewed {
                next_state: Some(state),
            });
        }
        let previous = self.last_state.replace(state);
        let was_playing = matches!(
            previous,
            Some(PlayerState::Playing | PlayerState::Buffering)
        );
        if state == PlayerState::Playing {
            self.play_fallback_at = None;
        }
        let progress = progress_ms.unwrap_or_else(|| self.device.lock().unwrap().progress_ms);
        let duration = duration_ms.or_else(|| self.current_duration()).unwrap_or(0);
        if progress >= REPLAY_AFTER_MS {
            self.replay_armed = true;
        }
        let ended = self.at_queue_end(state, was_playing);
        if state == PlayerState::Playing {
            self.near_end = duration > 0 && progress + NEAR_END_MS >= duration;
        }
        // A load that should play is still starting until PLAYING (the WiiM
        // goes PAUSED → BUFFERING → PLAYING; the bench stays PAUSED until
        // the fallback `play`): show it as buffering, not paused.
        let starting = self.play_fallback_at.is_some() && self.want_playing;
        let playing = match state {
            PlayerState::Playing => true,
            PlayerState::Buffering => self.want_playing,
            _ => starting,
        };
        let buffering =
            state == PlayerState::Buffering || (starting && state != PlayerState::Playing);
        {
            let mut device = self.device.lock().unwrap();
            device.progress_ms = progress;
            device.at = Some(Instant::now());
            device.playing = playing;
        }
        self.report(RenderReport::Status {
            playing,
            buffering,
            progress_ms: progress,
            duration_ms: duration,
        });
        if ended {
            tracing::info!(
                device = self.name(),
                "connect: the device reached the end of the queue"
            );
            self.ended_sent = true;
            self.want_playing = false;
            self.report(RenderReport::Ended);
        }
    }

    /// The plausible end-of-queue signals (repeat off, on the last item):
    /// STOPPED or IDLE after playing, or PAUSED after playing to within
    /// `NEAR_END_MS` of the end.
    fn at_queue_end(&self, state: PlayerState, was_playing: bool) -> bool {
        if self.repeat != RepeatMode::Off || self.ended_sent || !self.want_playing || !was_playing {
            return false;
        }
        let last = {
            let device = self.device.lock().unwrap();
            let view = self.view.lock().unwrap();
            device
                .cloud_item
                .as_deref()
                .is_some_and(|id| view.is_last(id))
        };
        last && match state {
            PlayerState::Stopped | PlayerState::Idle => true,
            PlayerState::Paused => self.near_end,
            _ => false,
        }
    }

    fn current_duration(&self) -> Option<u64> {
        let device = self.device.lock().unwrap();
        let id = device.cloud_item.as_deref()?;
        self.view.lock().unwrap().by_id(id)?.metadata.duration_ms
    }

    fn on_media(&mut self, media: MediaInfo) {
        if self.reported_item.as_deref() == Some(media.item_id.as_str()) && !self.replay_armed {
            return;
        }
        let known = self.view.lock().unwrap().by_id(&media.item_id).is_some();
        if known {
            self.on_media_resolved(media, false);
        } else {
            // The device ran off the copy (or someone else edited the
            // queue): re-read it, then map the item.
            self.unknown_item = Some(media);
            let _ = self.mirror.send(MirrorCommand::Resync);
        }
    }

    fn on_media_resolved(&mut self, media: MediaInfo, after_resync: bool) {
        let item = {
            let view = self.view.lock().unwrap();
            view.by_id(&media.item_id)
                .and_then(|e| e.engine.clone())
                .or_else(|| {
                    // Still unknown: the same track nearest where the device
                    // last was.
                    let track: u64 = media.media_id.parse().ok()?;
                    let near = self
                        .device
                        .lock()
                        .unwrap()
                        .item
                        .as_ref()
                        .map_or(0, |i| i.index);
                    view.entries
                        .iter()
                        .filter(|e| e.key.0 == track)
                        .filter_map(|e| e.engine.clone())
                        .min_by_key(|i| i.index.abs_diff(near))
                })
        };
        let Some(item) = item else {
            if after_resync {
                tracing::info!(
                    device = self.name(),
                    "connect: the device's item is not in the queue"
                );
            }
            return;
        };
        self.reported_item = Some(media.item_id.clone());
        self.replay_armed = false;
        self.near_end = false;
        self.ended_sent = false;
        {
            let mut device = self.device.lock().unwrap();
            device.item = Some(item.clone());
            device.cloud_item = Some(media.item_id);
            device.progress_ms = 0;
            device.at = Some(Instant::now());
        }
        let _ = self.mirror.send(MirrorCommand::Focus(item.clone()));
        self.report(RenderReport::Current(item));
    }

    fn on_server_error(&mut self, kind: ServerErrorKind, error: messages::ServerError) {
        self.note(CastNote::ServerError { kind, error });
        if self.dead || !self.loaded {
            return;
        }
        let now = Instant::now();
        match self.server_retry_at {
            Some(at) if now < at + SERVER_ERROR_BURST => {}
            Some(at) if now < at + self.options.server_error_window => {
                self.fatal(EndReason::ServerError);
            }
            _ => {
                // One retry: the token again, then a re-load at the device's
                // item and progress (§5.7).
                self.server_retry_at = Some(now);
                self.send_server_info();
                self.reload();
            }
        }
    }

    // ---- tokens (§5.5, TC-D2) ----

    fn schedule_refresh(&mut self) {
        let now = Instant::now();
        let at = match self.client.expires_at() {
            Some(expires) => {
                let margin = self.options.refresh_margin.as_secs() as i64;
                let wait = (expires - margin - unix_now()).max(0) as u64;
                now + Duration::from_secs(wait)
            }
            None => now + self.options.no_expiry_refresh,
        };
        let earliest = self
            .last_refresh
            .map_or(now, |last| last + self.options.min_refresh_gap);
        self.refresh_at = Some(at.max(earliest));
    }

    fn on_token_change(&mut self) {
        if self.dead {
            return;
        }
        tracing::info!(
            device = self.name(),
            "connect: the TIDAL token changed, updating the device"
        );
        self.send_server_info();
        self.token_note_until = Some(Instant::now() + TOKEN_NOTE_WAIT);
        self.schedule_refresh();
    }

    fn send_server_info(&mut self) {
        let Some(token) = self.client.access_token() else {
            return;
        };
        if self.session.is_none() {
            // Between sessions (the browse after a loss): the next one is
            // opened with the current token, and `rejoined` resends it.
            self.token_stale = true;
            return;
        }
        self.token_stale = false;
        let auth = ServerAuth {
            access_token: token.expose().to_string(),
            quality: self.quality,
        };
        self.dispatch(Kind::ServerInfo, move |s| s.dispatch_server_info(auth));
    }

    // ---- results and timers ----

    fn on_done(&mut self, done: Done) {
        match done {
            Done::Command { kind, result } => self.on_result(kind, result),
            Done::Refreshed(result) => {
                self.last_refresh = Some(Instant::now());
                match result {
                    Ok(_) => self.schedule_refresh(),
                    Err(oxitide_tidal::Error::Unauthorized) => self.fatal(EndReason::SignedOut),
                    Err(e) => {
                        tracing::info!(
                            error = describe(&e),
                            "connect: token refresh failed, trying again later"
                        );
                        self.refresh_at = Some(Instant::now() + REFRESH_RETRY);
                    }
                }
            }
            Done::Relocated(Ok((session, started, events))) => {
                tracing::info!(
                    device = self.name(),
                    joined = started.joined,
                    "connect: reconnected after a browse"
                );
                self.note(CastNote::Reconnect {
                    attempt: self.reconnect_attempt,
                    ok: true,
                    joined: started.joined,
                });
                self.session = Some(session);
                self.events = Some(events);
                self.rejoined(started.joined);
            }
            Done::Relocated(Err(e)) => {
                tracing::warn!(device = self.name(), error = %e, "connect: the device is gone");
                self.note(CastNote::Reconnect {
                    attempt: self.reconnect_attempt,
                    ok: false,
                    joined: false,
                });
                self.fatal(EndReason::Lost);
            }
            Done::Deleted { queue, ok } => {
                self.retiring.retain(|q| q != &queue);
                if !ok {
                    self.note(CastNote::QueueLeft(queue));
                }
            }
        }
    }

    fn on_result(&mut self, kind: Kind, result: Result<()>) {
        let sync = match kind {
            Kind::Load(id) | Kind::Refresh(id) => Some(id),
            _ => None,
        };
        if result.is_err() && matches!(kind, Kind::Volume) {
            // Whether the level arrived is unknown: send the next one.
            self.volume = None;
        }
        let (command, code) = match result {
            Ok(()) => {
                if let Some(id) = sync {
                    // Answered before its notice came (no sign took it yet).
                    if let Some(pending) = self.syncs.iter().find(|s| s.id == id) {
                        match &mut self.owed_notices {
                            Some((queue, count)) if *queue == pending.queue_id => *count += 1,
                            owed => *owed = Some((pending.queue_id.clone(), 1)),
                        }
                    }
                    self.took(id);
                }
                return;
            }
            // The device showed it has the queue (`sync_sign`): an answer
            // that never came is no failure (the bench, 2026-12-01).
            Err(Error::NoResult { .. }) if sync.is_some_and(|id| id <= self.synced_through) => {
                tracing::info!(
                    device = self.name(),
                    "connect: the device took the queue without answering"
                );
                return;
            }
            // The socket is down: the reconnect (or its end) tells. A token
            // that did not reach the device goes again on the rejoin.
            Err(Error::Disconnected) => {
                match kind {
                    Kind::ServerInfo => self.token_stale = true,
                    Kind::Load(id) | Kind::Refresh(id) => self.dropped(id),
                    _ => {}
                }
                return;
            }
            Err(Error::Rejected { command, code }) => (command, code),
            Err(Error::NoResult { command }) => (command, -1),
            Err(e) => {
                tracing::info!(device = self.name(), error = %e, "connect: a command failed");
                if let Some(id) = sync {
                    self.dropped(id);
                }
                return;
            }
        };
        self.note(CastNote::CommandFailed { command, code });
        if self.dead {
            return;
        }
        match kind {
            Kind::Load(_) => self.fatal(EndReason::LoadFailed),
            // The device refused to re-read the queue: the item it plays is
            // not in it (T67c: the mirror re-creates such revisions, so the
            // device moved where the copy did not follow). It answered, so
            // no "didn't respond"; its own copy is stale and it would refuse
            // the next select, so it is loaded again at its item (before the
            // sync is dropped, so held selects wait for that load). Nothing
            // when it already showed it took this refresh.
            Kind::Refresh(id) if code == UNKNOWN_ITEM => {
                if id > self.synced_through {
                    tracing::info!(
                        device = self.name(),
                        "connect: the device refused the refresh, loading it again"
                    );
                    self.reload();
                }
                self.dropped(id);
            }
            Kind::Refresh(id) => {
                self.not_responding();
                self.dropped(id);
            }
            // Refused while the device still read a new queue: once more,
            // after it took it (or right away if it has since).
            Kind::Select {
                item,
                retry: false,
                syncing: true,
            } if code == UNKNOWN_ITEM => {
                self.select_retry = Some(item);
                if self.syncs.is_empty() {
                    self.after_sync();
                }
            }
            Kind::Transport | Kind::Volume | Kind::Select { .. } | Kind::ServerInfo => {
                self.not_responding()
            }
        }
    }

    fn not_responding(&mut self) {
        let now = Instant::now();
        if self
            .not_responding_at
            .is_some_and(|at| now < at + self.options.not_responding_every)
        {
            return;
        }
        self.not_responding_at = Some(now);
        self.report(RenderReport::Error {
            code: "not_responding".into(),
            message: format!("{} didn't respond", self.name()),
        });
    }

    fn on_timer(&mut self) {
        let now = Instant::now();
        if self.play_fallback_at.is_some_and(|at| at <= now) {
            self.play_fallback_at = None;
            if self.last_state != Some(PlayerState::Playing) && self.want_playing && !self.dead {
                tracing::info!(
                    device = self.name(),
                    "connect: no PLAYING after the load, sending play"
                );
                self.dispatch(Kind::Transport, |s| s.dispatch(messages::play()));
            }
        }
        if self.refresh_at.is_some_and(|at| at <= now) {
            self.refresh_at = None;
            if !self.dead {
                let client = self.client.clone();
                let margin = self.options.refresh_margin;
                self.inflight.push(Box::pin(async move {
                    Done::Refreshed(client.ensure_fresh(margin).await)
                }));
            }
        }
        if self.token_note_until.is_some_and(|at| at <= now) {
            self.token_note_until = None;
            self.note(CastNote::TokenRenewed { next_state: None });
        }
        if let Some(since) = self.held_since {
            if self.unwritten_select_waits() && since + self.options.select_wait <= now {
                tracing::info!(
                    device = self.name(),
                    "connect: a selected item never reached the cloud queue"
                );
                self.held.pop_front();
                self.held_since = Some(now);
                self.flush_held();
            }
        }
    }

    /// A cast that cannot go on: tell the engine (and so the app, which
    /// stops it), and send nothing more.
    fn fatal(&mut self, reason: EndReason) {
        if self.dead {
            return;
        }
        self.dead = true;
        self.play_fallback_at = None;
        self.refresh_at = None;
        self.held.clear();
        tracing::warn!(
            device = self.name(),
            reason = reason.code(),
            "connect: the cast cannot go on"
        );
        match reason {
            EndReason::Lost => self.report(RenderReport::Lost),
            _ => self.report(RenderReport::Error {
                code: reason.code().into(),
                message: format!("{}: {}", self.name(), reason.code()),
            }),
        }
        self.set_phase(CastPhase::Ended(reason));
    }

    // ---- the end ----

    fn stop(&mut self, keep_playing: bool, done: oneshot::Sender<()>) {
        self.finished = true;
        self.mirror_task.abort();
        let session = self.session.take();
        if keep_playing {
            // Neither `endSession` nor the `DELETE` (TC-D3).
            drop(session);
            self.set_phase(CastPhase::Ended(EndReason::LeftPlaying));
            let _ = done.send(());
            return;
        }
        let queues = self.queues.clone();
        let mut left: Vec<LeftQueue> = std::mem::take(&mut self.retiring);
        if let Some((queue_id, etag)) = self.view.lock().unwrap().queue() {
            left.insert(0, LeftQueue { queue_id, etag });
        }
        let phase = self.phase.clone();
        let notes = self.notes.clone();
        let name = self.target.name.clone();
        tokio::spawn(async move {
            if let Some(session) = session {
                if let Err(e) = session.end(true).await {
                    tracing::info!(device = name.as_str(), error = %e, "connect: endSession failed");
                }
            }
            for queue in left {
                if let Err(e) = delete_queue(&queues, &queue.queue_id, queue.etag.as_ref()).await {
                    tracing::info!(
                        error = describe(&e),
                        "connect: could not delete the cloud queue"
                    );
                    let _ = notes.send(CastNote::QueueLeft(queue));
                }
            }
            if !matches!(*phase.borrow(), CastPhase::Ended(_)) {
                phase.send_replace(CastPhase::Ended(EndReason::Stopped));
            }
            let _ = done.send(());
        });
    }

    /// The exit path (TC-D10): `endSession` within half the budget, the
    /// `DELETE`s in what is left; returns the queues still on TIDAL's side.
    async fn end_now(&mut self, budget: Duration) -> Vec<LeftQueue> {
        let deadline = Instant::now() + budget;
        self.finished = true;
        self.mirror_task.abort();
        let mut left: Vec<LeftQueue> = std::mem::take(&mut self.retiring);
        if let Some((queue_id, etag)) = self.view.lock().unwrap().queue() {
            left.insert(0, LeftQueue { queue_id, etag });
        }
        if let Some(session) = self.session.take() {
            let _ = timeout(budget / 2, session.end(true)).await;
        }
        let mut still = Vec::new();
        for queue in left {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let deleted = !remaining.is_zero()
                && matches!(
                    timeout(
                        remaining,
                        delete_queue(&self.queues, &queue.queue_id, queue.etag.as_ref())
                    )
                    .await,
                    Ok(Ok(()))
                );
            if !deleted {
                still.push(queue);
            }
        }
        self.set_phase(CastPhase::Ended(EndReason::Stopped));
        still
    }
}
