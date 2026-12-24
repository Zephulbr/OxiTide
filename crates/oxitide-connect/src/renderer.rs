//! `ConnectRenderer`: the device session as the engine's `Renderer` (spec
//! §5.2–§5.5, TC-D1–TC-D4, TC-D11, TC-D13).
//!
//! **Runtime.** Each cast owns a small Tokio runtime (one worker thread,
//! `oxitide-cast`): the session's driver, the controller and the mirror run
//! there, and nothing runs once it is gone (spec §7). `connect` and
//! `reattach` may be awaited on any runtime (the app's async commands).
//! Dropping a `ConnectRenderer` shuts its runtime down with
//! `shutdown_background`, so it is safe inside an async command (the
//! `TidalResolver` rule); after `stop(false)` the runtime is first handed to
//! a short-lived thread that lets `endSession` and the queue `DELETE` finish
//! (at most [`STOP_GRACE`]).
//!
//! **Calls.** Every `Renderer` call is a send on an unbounded channel and
//! returns at once; nothing blocks the engine or calls back into it.
//! `stop` answers from the cached device state.
//!
//! **Credentials.** The user id and the access token come from the
//! `TidalClient` (TC-D2: never the refresh token); the token is refreshed
//! first when it is close to expiry or has no known expiry (§5.5).
//!
//! **Connections.** A cast talks to TIDAL on connections of its own
//! (`TidalClient::with_own_connections`): they end with its runtime, which
//! would take a request of the app's, or of the next cast's, with them.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxitide_audio::queue::RepeatMode as EngineRepeat;
use oxitide_audio::render::{Handback, RenderItem, RenderQueue, Renderer, ReportSender};
use oxitide_core::Quality;
use oxitide_tidal::connect_queue::ETag;
use oxitide_tidal::TidalClient;
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::controller::{self, Cmd, Controller, DeviceState, Mode, Parts, Reports};
use crate::error::{Error, Result};
use crate::messages::{DeviceMessage, PlayerState};
use crate::mirror::{self, describe, Mirror, MirrorTiming, View};
use crate::observe::{CastNote, CastOptions, CastPhase, CastSnapshot, LeftQueue};
use crate::session::{Events, Session, SessionEvent, Started, Target};

/// How long a stopped cast's runtime may keep running for `endSession` and
/// the queue `DELETE` after the renderer is dropped.
pub const STOP_GRACE: Duration = Duration::from_secs(10);

/// A runtime that is shut down without blocking when dropped.
struct OwnedRuntime(Option<Runtime>);

impl OwnedRuntime {
    fn new() -> Result<Self> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("oxitide-cast")
            .enable_all()
            .build()
            .map(|rt| Self(Some(rt)))
            .map_err(|e| Error::Connect(format!("cast runtime: {e}")))
    }

    fn handle(&self) -> Handle {
        self.0
            .as_ref()
            .expect("present until dropped")
            .handle()
            .clone()
    }
}

impl Drop for OwnedRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// A cast to one device. Hand an `Arc` of it to `Engine::start_render`
/// (keep a clone for the status, notes, snapshot and `end_now`).
pub struct ConnectRenderer {
    commands: mpsc::UnboundedSender<Cmd>,
    device: Arc<Mutex<DeviceState>>,
    view: Arc<Mutex<View>>,
    phase: watch::Receiver<CastPhase>,
    snapshot: watch::Receiver<CastSnapshot>,
    notes: Mutex<Option<mpsc::UnboundedReceiver<CastNote>>>,
    started: Started,
    stopping: Mutex<Option<oneshot::Receiver<()>>>,
    runtime: Mutex<Option<OwnedRuntime>>,
}

impl std::fmt::Debug for ConnectRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectRenderer")
            .field("phase", &*self.phase.borrow())
            .finish_non_exhaustive()
    }
}

impl Drop for ConnectRenderer {
    fn drop(&mut self) {
        let Some(runtime) = self.runtime.get_mut().unwrap().take() else {
            return;
        };
        let Some(done) = self.stopping.get_mut().unwrap().take() else {
            drop(runtime);
            return;
        };
        // `stop(false)`'s work runs on this runtime: let it finish on a
        // thread of its own (a failed spawn drops the closure, and with it
        // the runtime, without blocking). The timer is made inside
        // `block_on`: this thread has no runtime of its own, and a tokio
        // timer built outside one panics ("no reactor running").
        let _ = std::thread::Builder::new()
            .name("oxitide-cast-stop".into())
            .spawn(move || {
                if let Some(rt) = runtime.0.as_ref() {
                    rt.block_on(async {
                        let _ = tokio::time::timeout(STOP_GRACE, done).await;
                    });
                }
                drop(runtime);
            });
    }
}

/// What `reattach` found (TC-D11). Returned once per reattach, so the size
/// of `Rejoined` does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Reattached {
    /// The device rejoined the session. Hand the renderer to
    /// `Engine::start_render`: its `load` builds the map from the cloud
    /// queue and reports the device's item and status, so the engine
    /// follows the device; no queue is created and nothing is loaded.
    Rejoined {
        renderer: ConnectRenderer,
        /// The device's state as it reported it (`Unknown`: no report within
        /// `CastOptions::status_wait`).
        state: PlayerState,
        progress_ms: Option<u64>,
    },
    /// The device started a new session instead (`joined: false`): the old
    /// one, and its playback, are over. Delete the queue.
    Stopped,
    /// The cloud queue is gone (or the API is): delete nothing more.
    QueueGone,
}

impl std::fmt::Debug for Reattached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reattached::Rejoined {
                state, progress_ms, ..
            } => f
                .debug_struct("Rejoined")
                .field("state", state)
                .field("progress_ms", progress_ms)
                .finish_non_exhaustive(),
            Reattached::Stopped => f.write_str("Stopped"),
            Reattached::QueueGone => f.write_str("QueueGone"),
        }
    }
}

/// What a reattach needs of `cast.json`.
#[derive(Clone)]
pub struct SavedCast {
    pub queue_id: String,
    pub etag: Option<String>,
}

impl std::fmt::Debug for SavedCast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedCast").finish_non_exhaustive()
    }
}

/// Connects to `target` (TIDAL's CA only, TC-D7) and starts the session,
/// before the engine leaves local playback: a certificate or connect failure
/// leaves the PC playing. The cloud queue is created by the engine's `load`
/// (`Engine::start_render`). `reports` is the renderer end of the engine's
/// report channel.
pub async fn connect(
    target: Target,
    client: TidalClient,
    quality: Quality,
    reports: ReportSender,
    options: CastOptions,
) -> Result<ConnectRenderer> {
    connect_to(target, client, quality, Reports::Engine(reports), options).await
}

pub(crate) async fn connect_to(
    target: Target,
    client: TidalClient,
    quality: Quality,
    reports: Reports,
    options: CastOptions,
) -> Result<ConnectRenderer> {
    let runtime = OwnedRuntime::new()?;
    let client = client.with_own_connections();
    let opened = runtime
        .handle()
        .spawn(open(
            target.clone(),
            client.clone(),
            quality,
            options.clone(),
        ))
        .await
        .map_err(|_| Error::Disconnected)??;
    Ok(assemble(
        runtime,
        Mode::Fresh,
        target,
        client,
        quality,
        reports,
        options,
        opened,
        View::default(),
        Vec::new(),
    ))
}

/// TC-D11's *Reconnect*: `startSession` on the device of a cast left
/// running (*Leave it playing*, a crash), then the device's status and the
/// cloud queue as saved. See [`Reattached`].
pub async fn reattach(
    target: Target,
    client: TidalClient,
    quality: Quality,
    saved: SavedCast,
    reports: ReportSender,
    options: CastOptions,
) -> Result<Reattached> {
    reattach_to(
        target,
        client,
        quality,
        saved,
        Reports::Engine(reports),
        options,
    )
    .await
}

pub(crate) async fn reattach_to(
    target: Target,
    client: TidalClient,
    quality: Quality,
    saved: SavedCast,
    reports: Reports,
    options: CastOptions,
) -> Result<Reattached> {
    let runtime = OwnedRuntime::new()?;
    let client = client.with_own_connections();
    let job = {
        let (target, client, options) = (target.clone(), client.clone(), options.clone());
        runtime.handle().spawn(async move {
            let opened = open(target, client.clone(), quality, options.clone()).await?;
            rejoin(opened, &client, &saved, &options).await
        })
    };
    let found = job.await.map_err(|_| Error::Disconnected)??;
    let Found::Rejoined {
        opened,
        view,
        backlog,
        state,
        progress_ms,
    } = found
    else {
        return Ok(match found {
            Found::Stopped => Reattached::Stopped,
            _ => Reattached::QueueGone,
        });
    };
    let renderer = assemble(
        runtime,
        Mode::Reattach,
        target,
        client,
        quality,
        reports,
        options,
        opened,
        view,
        backlog,
    );
    Ok(Reattached::Rejoined {
        renderer,
        state,
        progress_ms,
    })
}

struct Opened {
    session: Session,
    started: Started,
    events: Events,
    tokens: watch::Receiver<u64>,
}

#[allow(clippy::large_enum_variant)]
enum Found {
    Rejoined {
        opened: Opened,
        view: View,
        backlog: Vec<SessionEvent>,
        state: PlayerState,
        progress_ms: Option<u64>,
    },
    Stopped,
    QueueGone,
}

/// The token refreshed if due, then the session (on the cast's runtime).
async fn open(
    target: Target,
    client: TidalClient,
    quality: Quality,
    options: CastOptions,
) -> Result<Opened> {
    match client.ensure_fresh(options.refresh_margin).await {
        Ok(_) => {}
        Err(oxitide_tidal::Error::Unauthorized) => return Err(Error::SignedOut),
        Err(e) => tracing::info!(
            error = describe(&e),
            "connect: could not refresh the token first, using the current one"
        ),
    }
    // Subscribed before the token is read: a refresh after this point is
    // sent to the device.
    let tokens = client.token_changes();
    let credentials = controller::credentials(&client, quality)?;
    let (session, started, events) =
        Session::connect(target, credentials, options.session.clone()).await?;
    Ok(Opened {
        session,
        started,
        events,
        tokens,
    })
}

async fn rejoin(
    mut opened: Opened,
    client: &TidalClient,
    saved: &SavedCast,
    options: &CastOptions,
) -> Result<Found> {
    if !opened.started.joined {
        tracing::info!("connect: reattach: the device started a new session");
        let _ = opened.session.end(false).await;
        return Ok(Found::Stopped);
    }
    let queues = client.connect_queues();
    let (items, etag) = match mirror::read_queue(&queues, &saved.queue_id).await {
        Ok(read) => read,
        Err(oxitide_tidal::Error::NotFound(_)) => {
            tracing::info!("connect: reattach: the cloud queue is gone");
            let _ = opened.session.end(false).await;
            return Ok(Found::QueueGone);
        }
        Err(e) => return Err(Error::from_queue(&e)),
    };
    // What the device says about itself after the rejoin.
    let deadline = Instant::now() + options.status_wait;
    let mut backlog = Vec::new();
    let (mut status, mut media) = (None, false);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, opened.events.recv()).await {
        match &event {
            SessionEvent::Message(DeviceMessage::PlayerStatus {
                state, progress_ms, ..
            }) => status = Some((*state, *progress_ms)),
            SessionEvent::Message(DeviceMessage::MediaChanged(_)) => media = true,
            _ => {}
        }
        backlog.push(event);
        if status.is_some() && media {
            break;
        }
    }
    let (state, progress_ms) = status.unwrap_or((PlayerState::Unknown, None));
    tracing::info!(?state, "connect: reattach: the device rejoined");
    let view = View {
        queue_id: Some(saved.queue_id.clone()),
        etag: Some(etag),
        entries: mirror::entries_from_cloud(&items),
        ..View::default()
    };
    Ok(Found::Rejoined {
        opened,
        view,
        backlog,
        state,
        progress_ms,
    })
}

#[allow(clippy::too_many_arguments)]
fn assemble(
    runtime: OwnedRuntime,
    mode: Mode,
    target: Target,
    client: TidalClient,
    quality: Quality,
    reports: Reports,
    options: CastOptions,
    opened: Opened,
    view: View,
    backlog: Vec<SessionEvent>,
) -> ConnectRenderer {
    let handle = runtime.handle();
    let snapshot = CastSnapshot {
        device_id: target.id.clone(),
        device_name: target.name.clone(),
        session_id: opened.session.session_id(),
        queue_id: view.queue_id.clone(),
        etag: view.etag.clone(),
        queue_rev: 0,
    };
    let view = Arc::new(Mutex::new(view));
    let device = Arc::new(Mutex::new(DeviceState::default()));
    let (phase_tx, phase_rx) = watch::channel(match mode {
        Mode::Fresh => CastPhase::Loading,
        Mode::Reattach => CastPhase::Casting,
    });
    let (snapshot_tx, snapshot_rx) = watch::channel(snapshot);
    let (notes_tx, notes_rx) = mpsc::unbounded_channel();
    let (commands_tx, commands_rx) = mpsc::unbounded_channel();
    let (mirror_tx, mirror_rx) = mpsc::unbounded_channel();
    let (mirror_events_tx, mirror_events_rx) = mpsc::unbounded_channel();
    let mirror = Mirror::new(
        client.connect_queues(),
        view.clone(),
        device.clone(),
        mirror_events_tx,
        mirror_rx,
        MirrorTiming {
            coalesce: options.coalesce,
            coalesce_max: options.coalesce_max,
        },
    );
    let mirror_task = handle.spawn(mirror.run());
    let started = opened.started.clone();
    let controller = Controller::new(Parts {
        target,
        client,
        quality,
        options,
        session: opened.session,
        started: opened.started,
        events: opened.events,
        backlog,
        mode,
        reports,
        view: view.clone(),
        device: device.clone(),
        phase: phase_tx,
        snapshot: snapshot_tx,
        notes: notes_tx,
        commands: commands_rx,
        tokens: opened.tokens,
        mirror: (mirror_tx, mirror_task),
        mirror_events: mirror_events_rx,
    });
    handle.spawn(controller.run());
    ConnectRenderer {
        commands: commands_tx,
        device,
        view,
        phase: phase_rx,
        snapshot: snapshot_rx,
        notes: Mutex::new(Some(notes_rx)),
        started,
        stopping: Mutex::new(None),
        runtime: Mutex::new(Some(runtime)),
    }
}

impl ConnectRenderer {
    fn send(&self, command: Cmd) {
        let _ = self.commands.send(command);
    }

    /// What `notifySessionStarted` said when the cast began.
    pub fn started(&self) -> &Started {
        &self.started
    }

    /// The cast's phase; `Ended` says why the app should stop it.
    pub fn phase(&self) -> watch::Receiver<CastPhase> {
        self.phase.clone()
    }

    /// The cast log's notes (spec §8). Once: later calls get `None`.
    pub fn take_notes(&self) -> Option<mpsc::UnboundedReceiver<CastNote>> {
        self.notes.lock().unwrap().take()
    }

    /// What `cast.json` holds; `changed()` fires when it moves (after a
    /// queue write, a re-create, a reconnect).
    pub fn snapshot(&self) -> watch::Receiver<CastSnapshot> {
        self.snapshot.clone()
    }

    /// The exit path (TC-D10), from a thread outside the cast's runtime:
    /// `endSession { stopCasting: true }` within half of `budget`, the queue
    /// `DELETE` in what is left. Returns the queues still on TIDAL's side,
    /// for `cast.json`'s list. Call it instead of `stop`, not after it.
    pub fn end_now(&self, budget: Duration) -> Vec<LeftQueue> {
        let known = || {
            self.view
                .lock()
                .unwrap()
                .queue()
                .map(|(queue_id, etag)| LeftQueue { queue_id, etag })
                .into_iter()
                .collect::<Vec<_>>()
        };
        let (reply, answer) = std::sync::mpsc::channel();
        if self.commands.send(Cmd::EndNow { budget, reply }).is_err() {
            return known();
        }
        answer
            .recv_timeout(budget + Duration::from_millis(50))
            .unwrap_or_else(|_| known())
    }

    /// The streaming quality changed while casting: the device gets both
    /// server infos again with it (`updateServerInfo`), so it applies from
    /// the next track; later loads and reconnects use it too. Returns at
    /// once, like the `Renderer` calls.
    pub fn set_quality(&self, quality: Quality) {
        self.send(Cmd::Quality(quality));
    }

    /// The cloud queue and its ETag now (for the app's own records).
    pub fn queue(&self) -> Option<(String, Option<ETag>)> {
        self.view.lock().unwrap().queue()
    }

    /// The map as the mirror holds it: each cloud item id and its engine
    /// item.
    #[cfg(test)]
    pub(crate) fn map(&self) -> Vec<(String, Option<RenderItem>)> {
        self.view
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|e| (e.id.clone(), e.engine.clone()))
            .collect()
    }
}

impl Renderer for ConnectRenderer {
    fn load(&self, queue: &RenderQueue, start: usize, position_ms: u64, play: bool) {
        self.send(Cmd::Load {
            queue: queue.clone(),
            start,
            position_ms,
            play,
        });
    }

    fn play(&self) {
        self.send(Cmd::Play);
    }

    fn pause(&self) {
        self.send(Cmd::Pause);
    }

    fn seek(&self, position_ms: u64) {
        self.send(Cmd::Seek(position_ms));
    }

    fn select(&self, item: &RenderItem) {
        self.send(Cmd::Select(item.clone()));
    }

    fn set_volume(&self, level: f32) {
        self.send(Cmd::Volume(level));
    }

    fn set_repeat(&self, mode: EngineRepeat) {
        self.send(Cmd::Repeat(mode));
    }

    fn queue_changed(&self, queue: &RenderQueue) {
        self.send(Cmd::Queue(queue.clone()));
    }

    fn stop(&self, keep_playing: bool) -> Option<Handback> {
        let handback = self.device.lock().unwrap().handback();
        let (done, finished) = oneshot::channel();
        if self.commands.send(Cmd::Stop { keep_playing, done }).is_ok() {
            *self.stopping.lock().unwrap() = Some(finished);
        }
        handback
    }
}
