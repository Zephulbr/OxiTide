//! The app's cast (spec §3 TC-D3, TC-D8, TC-D10–TC-D13, §5.4–§5.7; plan
//! `2026-11-28-v2-m6b-connect.md`, T63): one cast at a time, from `cast_to` (or the phone's
//! `remote_cast_to`, or a reattach) to its stop, with the `cast_changed` status the UI
//! follows, `cast.json` ([`Records`]), the known devices and the cast log.
//!
//! **A cast.** `cast_to` checks what it can without the network (devices on, signed in, a
//! TIDAL item in the queue, no cast running), browses at most 5 s for the device's id
//! ([`Finder`]), connects ([`oxitide_connect::connect`]: TIDAL's CA, `startSession`) while
//! the PC keeps playing, then hands the queue over (`Engine::start_render`) and returns
//! once the device has the queue (`CastPhase::Casting`). A failure it returns is never
//! also raised as a notice (the UI shows the code it returns).
//!
//! **While it runs**, a watcher task per cast follows the adapter's phase (reconnecting,
//! casting), its notes (the cast log, TC-D4's count, queues left to delete) and its
//! snapshot (`cast.json`, debounced). An end nobody asked for (`Ended(reason)`) is handed
//! back like a stop (`Engine::stop_render(false)`: paused on the device's item and
//! position) and raises the reason's notice. The watcher ends when the adapter's notes
//! close, which is when its stop work (`endSession`, the queue `DELETE`) is done.
//!
//! **Stops**: `stop` (the desktop's and the phone's *Stop*, the quit's *Leave it
//! playing*), `end_now` (the exits that cannot ask, and the quit's *Stop*: TC-D10's
//! budget, from a thread outside the cast runtime).
//!
//! **Locks.** `slot` is a leaf: nothing is called and nothing is dropped under it (an old
//! renderer is dropped after it is released, the `TidalResolver` rule). Events are
//! emitted after it is released.
//!
//! **Logs** never carry a token, the user id, a session or queue id, or an address; the
//! device by its name only.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use oxitide_audio::engine::Engine;
use oxitide_audio::render::{is_castable, report_channel, CastError, CastInfo, Renderer};
use oxitide_connect::{
    CastNote, CastOptions, CastPhase, CastSnapshot, ConnectRenderer, Device, DeviceId, EndReason,
    PlayerState, Reattached, SavedCast, Target,
};
use oxitide_core::Quality;
use oxitide_tidal::connect_queue::ETag;
use oxitide_tidal::TidalClient;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::known::KnownDevices;
use super::log::{
    CastEvent, CastLog, NextState, ReattachFound, ServerErrorKind, StartedBy, StopReason,
};
use super::records::{has_cast, Records};
use super::store::{CastRecord, CastStore, QueueToDelete};
use super::BROWSE_TIMEOUT;
use crate::config::ConnectOnQuit;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// How long `cast_to` waits for the device to have the queue (the cloud queue's create
/// and `loadCloudQueue`, each bounded by the adapter's own timeouts).
const LOAD_WAIT: Duration = Duration::from_secs(30);
/// `cast.json` follows the adapter's snapshot after this much quiet.
const SNAPSHOT_DEBOUNCE: Duration = Duration::from_millis(500);
/// How long a stopped cast's watcher waits for the adapter's stop work.
const STOP_WAIT: Duration = Duration::from_secs(11);
/// TC-D10: the exits that cannot ask.
pub const EXIT_BUDGET: Duration = Duration::from_millis(300);
/// The quit dialog's (or the setting's) *Stop the device*: a little more than an exit
/// that cannot ask, still well inside a second.
pub const QUIT_BUDGET: Duration = Duration::from_millis(800);
/// A device id longer than this is not one (a TXT `id` is short).
const ID_MAX_BYTES: usize = 256;

/// `<code>: <message>`: the UI shows the code only; the message is for logs.
fn fail(code: &str, message: impl std::fmt::Display) -> String {
    format!("{code}: {message}")
}

// ---- the shapes the UI reads (plan, "T63 and T64: the shapes they share") ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CastPhaseDto {
    Idle,
    Connecting,
    Casting,
    Reconnecting,
    Stopping,
}

/// The device of a cast. `id` is its TXT `id`; the UI shows only `name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CastTargetDto {
    pub id: String,
    pub name: String,
}

/// One-shot: only the `cast_changed` event that raises it carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CastNoticeDto {
    pub code: &'static str,
    pub device_name: String,
    pub count: Option<u64>,
}

/// `get_cast_status` and the `cast_changed` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CastStatusDto {
    pub phase: CastPhaseDto,
    pub device: Option<CastTargetDto>,
    pub notice: Option<CastNoticeDto>,
    /// The device name of an unanswered reattach offer (TC-D11).
    pub reattach_offer: Option<String>,
}

/// `cast_reattach_offer` and `cast_quit_ask`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CastPromptDto {
    pub device_name: String,
}

/// The phone's *Play on* list (camelCase, as the remote's wire types are).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCastDevice {
    pub id: String,
    pub name: String,
    pub found: bool,
}

/// `answer_cast_quit`'s choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitChoice {
    Stop,
    Leave,
    Cancel,
}

/// What a quit does about the cast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuitStep {
    /// Nothing is casting: quit.
    Exit,
    /// Show the window and ask (`cast_quit_ask` with the device's name).
    Ask(String),
    /// Stop the device (`end_now`), then quit.
    Stop,
    /// Leave it playing (`stop(true)`), then quit.
    Leave,
}

/// What the app hands a cast command: read from `AppState` by the command, built by hand
/// in tests.
#[derive(Clone)]
pub struct CastContext {
    pub engine: Option<Engine>,
    pub client: Option<TidalClient>,
    pub show_devices: bool,
    pub quality: Quality,
}

/// Where the controller's events go (the Tauri window; a recorder in tests).
pub trait CastUi: Send + Sync {
    fn status(&self, status: &CastStatusDto);
    fn reattach_offer(&self, device_name: &str);
    fn quit_ask(&self, device_name: &str);
    /// A cast ended because TIDAL refused the token's refresh (§5.5): the app's own
    /// session-expired path.
    fn signed_out(&self) {}
}

/// Finds devices by their TXT ids, within `timeout` (TC-D8). The app's is an mDNS browse
/// for those ids only; tests answer from a list and never open multicast.
pub trait Finder: Send + Sync {
    fn find(&self, ids: Vec<DeviceId>, timeout: Duration) -> BoxFuture<Vec<Device>>;
}

/// `oxitide_connect::browse` for `ids`, until each answered or the time is up. The
/// socket closes when it returns.
pub struct MdnsFinder;

impl Finder for MdnsFinder {
    fn find(&self, ids: Vec<DeviceId>, timeout: Duration) -> BoxFuture<Vec<Device>> {
        Box::pin(async move {
            let mut browse = match oxitide_connect::browse(timeout, Some(ids.as_slice())) {
                Ok(browse) => browse,
                Err(e) => {
                    tracing::info!("connect: the browse did not start: {e}");
                    return Vec::new();
                }
            };
            let mut found: Vec<Device> = Vec::new();
            while let Some(event) = browse.next().await {
                match event {
                    oxitide_connect::BrowseEvent::Found(device) if ids.contains(&device.id) => {
                        found.retain(|d| d.id != device.id);
                        found.push(device);
                        if found.len() == ids.len() {
                            break;
                        }
                    }
                    oxitide_connect::BrowseEvent::Found(_) => {}
                    oxitide_connect::BrowseEvent::Gone(id) => found.retain(|d| d.id != id),
                }
            }
            found
        })
    }
}

// ---- the controller ----

/// A stop the watcher is told about before the adapter's phase moves.
struct Stopping {
    keep: bool,
}

/// How `install`'s wait for the device's queue ended.
enum Loaded {
    Phase(CastPhase),
    Stopped(Stopping),
}

struct Active {
    gen: u64,
    device: CastTargetDto,
    phase: CastPhaseDto,
    /// Set once the engine casts to it; `None` while connecting.
    renderer: Option<Arc<ConnectRenderer>>,
    engine: Engine,
    watcher: Option<mpsc::UnboundedSender<Stopping>>,
    /// A stop that arrived while connecting: the cast is dropped once connected.
    cancelled: bool,
}

/// TC-D11: a device found at startup, playing the cast `cast.json` describes.
struct Offer {
    record: CastRecord,
    target: Target,
}

#[derive(Default)]
struct Slot {
    active: Option<Active>,
    offer: Option<Offer>,
}

struct Shared {
    known: Arc<KnownDevices>,
    log: Arc<CastLog>,
    records: Arc<Records>,
    finder: Arc<dyn Finder>,
    options: CastOptions,
    ui: RwLock<Option<Arc<dyn CastUi>>>,
    slot: Mutex<Slot>,
    next_gen: AtomicU64,
}

pub struct Controller {
    shared: Arc<Shared>,
}

impl Controller {
    pub fn new(known: Arc<KnownDevices>, log: Arc<CastLog>, store: Arc<CastStore>) -> Self {
        Self::with_parts(
            known,
            log,
            store,
            Arc::new(MdnsFinder),
            CastOptions::default(),
        )
    }

    pub fn with_parts(
        known: Arc<KnownDevices>,
        log: Arc<CastLog>,
        store: Arc<CastStore>,
        finder: Arc<dyn Finder>,
        options: CastOptions,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                known,
                log,
                records: Arc::new(Records::new(store)),
                finder,
                options,
                ui: RwLock::new(None),
                slot: Mutex::new(Slot::default()),
                next_gen: AtomicU64::new(1),
            }),
        }
    }

    /// Where events go from now on (the window, at setup).
    pub fn set_ui(&self, ui: Arc<dyn CastUi>) {
        *self.shared.ui.write().unwrap() = Some(ui);
    }

    /// `get_cast_status`.
    pub fn status(&self) -> CastStatusDto {
        self.shared.status(None)
    }

    /// `RemoteState.castAvailable`: devices on and a known device (no browse, TC-D8).
    pub fn cast_available(&self, show_devices: bool) -> bool {
        show_devices && !self.shared.known.list().is_empty()
    }

    /// A streaming-quality change while casting (Settings → Sources): the device gets it
    /// with `updateServerInfo`, from its next track. Nothing restarts on the PC.
    pub fn set_quality(&self, quality: Quality) {
        let renderer = {
            let slot = self.shared.slot.lock().unwrap();
            slot.active.as_ref().and_then(|a| a.renderer.clone())
        };
        if let Some(renderer) = &renderer {
            renderer.set_quality(quality);
        }
        drop(renderer);
    }

    /// An engine error. `cast_not_responding` (the adapter's, at most once a minute) is
    /// the one notice that does not end the cast; the ends come from the adapter's phase.
    pub fn engine_error(&self, code: &str) {
        if code != "cast_not_responding" {
            return;
        }
        let device = {
            let slot = self.shared.slot.lock().unwrap();
            slot.active
                .as_ref()
                .filter(|a| a.renderer.is_some())
                .map(|a| a.device.name.clone())
        };
        if let Some(device_name) = device {
            self.shared.emit(Some(CastNoticeDto {
                code: "not_responding",
                device_name,
                count: None,
            }));
        }
    }

    /// `cast_to` (`by` desktop) and `remote_cast_to` (`by` phone; the caller checked the
    /// known list). `hint` is the device's name if the app knows it, for the connecting
    /// phase before the browse answers.
    pub async fn cast_to(
        &self,
        ctx: CastContext,
        device_id: String,
        hint: Option<String>,
        by: StartedBy,
    ) -> Result<(), String> {
        if !ctx.show_devices {
            return Err(fail("devices_off", "Show Connect devices is off"));
        }
        let client = ctx
            .client
            .clone()
            .ok_or_else(|| fail("signed_out", "not signed in to TIDAL"))?;
        let engine = ctx
            .engine
            .clone()
            .ok_or_else(|| fail("failed", "playback is not ready"))?;
        if !engine.state().queue.iter().any(is_castable) {
            return Err(fail("nothing_to_cast", "the queue has no TIDAL track"));
        }
        if device_id.is_empty() || device_id.len() > ID_MAX_BYTES {
            return Err(fail("not_found", "not a device id"));
        }
        let device = CastTargetDto {
            id: device_id.clone(),
            name: hint.map(|n| super::clean_name(&n)).unwrap_or_default(),
        };
        let gen = self.shared.begin(device, engine.clone())?;
        let result = self
            .connect_and_start(gen, ctx.quality, client, engine, device_id, by)
            .await;
        if result.is_err() {
            self.shared.abandon(gen);
        }
        result
    }

    async fn connect_and_start(
        &self,
        gen: u64,
        quality: Quality,
        client: TidalClient,
        engine: Engine,
        device_id: String,
        by: StartedBy,
    ) -> Result<(), String> {
        let shared = &self.shared;
        let id = DeviceId::new(device_id.clone());
        let found = shared
            .finder
            .find(vec![id.clone()], BROWSE_TIMEOUT)
            .await
            .into_iter()
            .find(|device| device.id == id);
        let Some(device) = found else {
            return Err(fail("not_found", "the device did not answer the browse"));
        };
        let Some(target) = Target::from_device(&device) else {
            return Err(fail("not_found", "the device has no usable address"));
        };
        let name = super::clean_name(&device.name);
        shared.rename(gen, &name);
        let (sender, receiver) = report_channel();
        let renderer =
            oxitide_connect::connect(target, client, quality, sender, shared.options.clone())
                .await
                .map_err(|e| fail(e.code(), &e))?;
        let device = CastTargetDto {
            id: device_id,
            name,
        };
        self.install(gen, Arc::new(renderer), engine, receiver, device, by)
            .await
    }

    /// The handover: the engine casts to `renderer`, then `cast_to` waits for the device
    /// to have the queue. Shared by a fresh cast and a reattach.
    async fn install(
        &self,
        gen: u64,
        renderer: Arc<ConnectRenderer>,
        engine: Engine,
        receiver: oxitide_audio::render::ReportReceiver,
        device: CastTargetDto,
        by: StartedBy,
    ) -> Result<(), String> {
        let shared = &self.shared;
        if shared.cancelled(gen) {
            let _ = renderer.stop(false);
            shared.abandon(gen);
            return Ok(());
        }
        let info = CastInfo {
            device_name: device.name.clone(),
            device_id: device.id.clone(),
        };
        if let Err(e) = engine.start_render(renderer.clone() as Arc<dyn Renderer>, info, receiver) {
            let _ = renderer.stop(false);
            return Err(match e {
                oxitide_audio::Error::Cast(CastError::NothingToCast) => {
                    fail("nothing_to_cast", "the queue has no TIDAL track")
                }
                oxitide_audio::Error::Cast(CastError::AlreadyCasting) => {
                    fail("already_casting", "a cast is running")
                }
                other => fail("failed", other),
            });
        }
        // From here a stop goes through the engine.
        let Some(mut stops) = shared.attach(gen, renderer.clone()) else {
            let _ = engine.stop_render(false);
            shared.abandon(gen);
            return Ok(());
        };
        let mut phase = renderer.phase();
        let waited = tokio::time::timeout(LOAD_WAIT, async {
            let mut stops_open = true;
            loop {
                tokio::select! {
                    changed = phase.wait_for(|p| !matches!(p, CastPhase::Loading)) => {
                        return Loaded::Phase(match changed {
                            Ok(phase) => *phase,
                            Err(_) => CastPhase::Ended(EndReason::Lost),
                        });
                    }
                    stop = stops.recv(), if stops_open => match stop {
                        Some(stop) => return Loaded::Stopped(stop),
                        None => stops_open = false,
                    },
                }
            }
        })
        .await;
        let reached = match waited {
            // Stopped while it loaded: `cast_to` answers now, and the watcher sees the
            // stop's work through (its notes list a queue whose `DELETE` failed).
            Ok(Loaded::Stopped(stop)) => {
                tokio::spawn(watch(
                    shared.clone(),
                    gen,
                    renderer,
                    engine,
                    stops,
                    Some(stop),
                ));
                return Ok(());
            }
            Ok(Loaded::Phase(phase)) => Some(phase),
            Err(_) => None,
        };
        match reached {
            Some(CastPhase::Casting | CastPhase::Reconnecting { .. }) => {}
            // Stopped while it loaded (the phase won the race with the stop's message,
            // which the watcher reads).
            Some(CastPhase::Ended(EndReason::Stopped | EndReason::LeftPlaying)) => {
                tokio::spawn(watch(shared.clone(), gen, renderer, engine, stops, None));
                return Ok(());
            }
            Some(CastPhase::Ended(reason)) => {
                let _ = engine.stop_render(false);
                return Err(fail(reason.code(), "the cast did not start"));
            }
            Some(CastPhase::Loading) | None => {
                let _ = engine.stop_render(false);
                return Err(fail("failed", "the device did not load the queue"));
            }
        }
        if !shared.live(gen) {
            // Stopped just as it reached the device: no record, no known device; the
            // watcher reads the stop's message and sees its work through.
            tokio::spawn(watch(shared.clone(), gen, renderer, engine, stops, None));
            return Ok(());
        }
        let record = record_from(&renderer.snapshot().borrow(), &device);
        let records = shared.records.clone();
        blocking(move || records.start(gen, record)).await;
        if by == StartedBy::Desktop {
            let known = shared.known.clone();
            let (id, name) = (device.id.clone(), device.name.clone());
            if let Some(Err(e)) = blocking(move || known.record(&id, &name)).await {
                tracing::warn!("connect: the known device was not saved: {e}");
            }
        }
        shared.log.record(CastEvent::CastStarted {
            by,
            device: device.name.clone(),
        });
        tokio::spawn(watch(shared.clone(), gen, renderer, engine, stops, None));
        // A startup offer for this device is answered by this cast (`Records::start`
        // moved its queue to the leftovers).
        let offer = shared.take_offer_for(&device.id);
        shared.set_phase(gen, CastPhaseDto::Casting);
        if offer.is_some() {
            drop(offer);
            shared.emit(None);
        }
        Ok(())
    }

    /// *Stop* (desktop, phone) and the quit's *Leave it playing* (`keep`): the engine
    /// takes the queue back, paused on the device's item and position (TC-D13). With
    /// `keep` the device is left playing and `cast.json` kept for the next start.
    /// Returns at once; the adapter's `endSession` and `DELETE` follow in the background.
    pub fn stop(&self, keep: bool, reason: StopReason) {
        let shared = &self.shared;
        let (gen, renderer, engine, watcher) = {
            let mut slot = shared.slot.lock().unwrap();
            let Some(active) = slot.active.as_mut() else {
                return;
            };
            if active.renderer.is_none() {
                active.cancelled = true;
                return;
            }
            active.phase = CastPhaseDto::Stopping;
            (
                active.gen,
                active.renderer.clone(),
                active.engine.clone(),
                active.watcher.clone(),
            )
        };
        shared.emit(None);
        if let Some(watcher) = &watcher {
            let _ = watcher.send(Stopping { keep });
        }
        let _ = engine.stop_render(keep);
        if keep {
            // Before a quit: written now, with the time since the quit starting here.
            shared.records.touch(gen);
        }
        shared.log.record(CastEvent::CastStopped { reason });
        let removed = shared.end_active(gen);
        drop((renderer, removed));
        shared.emit(None);
    }

    /// The exit path (TC-D10) and the quit's *Stop*: `endSession` and the queue `DELETE`
    /// within `budget`, from the calling thread (never the cast's runtime). Queues it
    /// could not delete go to `cast.json`'s list. Whether a cast was running.
    pub fn end_now(&self, budget: Duration, reason: StopReason) -> bool {
        let shared = &self.shared;
        let active = shared.slot.lock().unwrap().active.take();
        let Some(active) = active else {
            return false;
        };
        let Some(renderer) = active.renderer.clone() else {
            return false;
        };
        if let Some(watcher) = &active.watcher {
            let _ = watcher.send(Stopping { keep: false });
        }
        let left = renderer.end_now(budget);
        for queue in left {
            shared.records.add_leftover(left_queue(queue));
        }
        shared.records.finish(active.gen, false, false);
        shared.log.record(CastEvent::CastStopped { reason });
        drop((renderer, active));
        shared.emit(None);
        true
    }

    /// What a quit does (TC-D3): nothing while not casting; else the setting's choice.
    pub fn quit_step(&self, on_quit: ConnectOnQuit) -> QuitStep {
        let slot = self.shared.slot.lock().unwrap();
        let Some(active) = slot.active.as_ref().filter(|a| a.renderer.is_some()) else {
            return QuitStep::Exit;
        };
        match on_quit {
            ConnectOnQuit::Ask => QuitStep::Ask(active.device.name.clone()),
            ConnectOnQuit::Stop => QuitStep::Stop,
            ConnectOnQuit::Leave => QuitStep::Leave,
        }
    }

    /// The quit dialog's answer, as a step: `Cancel` is `None` (stay).
    pub fn quit_answer(&self, choice: QuitChoice) -> Option<QuitStep> {
        let on_quit = match choice {
            QuitChoice::Cancel => return None,
            QuitChoice::Stop => ConnectOnQuit::Stop,
            QuitChoice::Leave => ConnectOnQuit::Leave,
        };
        Some(self.quit_step(on_quit))
    }

    // ---- the phone (TC-D12) ----

    /// `remote_cast_devices`: the known devices, each found or not by one browse of at
    /// most 5 s for their ids. `[]`, with no socket, with devices off or none known.
    pub async fn remote_devices(&self, show_devices: bool) -> Vec<RemoteCastDevice> {
        if !show_devices {
            return Vec::new();
        }
        let known = self.shared.known.list();
        if known.is_empty() {
            return Vec::new();
        }
        let ids = known.iter().map(|d| DeviceId::new(d.id.clone())).collect();
        let found = self.shared.finder.find(ids, BROWSE_TIMEOUT).await;
        known
            .into_iter()
            .map(|device| RemoteCastDevice {
                found: found.iter().any(|f| f.id.as_str() == device.id),
                id: device.id,
                name: device.name,
            })
            .collect()
    }

    /// `remote_cast_to`: a known device only, and only with devices on (`forbidden`
    /// otherwise; the phone's word is never enough). The desktop's own path, recorded as
    /// the phone's: it never adds a known device.
    pub async fn remote_cast_to(&self, ctx: CastContext, device_id: String) -> Result<(), String> {
        if !ctx.show_devices {
            return Err(fail("forbidden", "Show Connect devices is off"));
        }
        let Some(known) = self
            .shared
            .known
            .list()
            .into_iter()
            .find(|d| d.id == device_id)
        else {
            return Err(fail("forbidden", "not a device this PC has cast to"));
        };
        self.cast_to(ctx, device_id, Some(known.name), StartedBy::Phone)
            .await
    }

    // ---- startup and reattach (TC-D10, TC-D11) ----

    /// Whether `cast.json` exists (one `stat`; the startup's only cost without one).
    pub fn has_saved_cast(&self) -> bool {
        self.shared.records.store().exists()
    }

    /// After `startup_background_done`, only when `cast.json` exists (spec §7: with no file
    /// nothing runs): the queues left to delete go, then one 5 s browse for the cast's
    /// device. Found: the reattach offer. Not found: its queue and the file go. `client`
    /// resolves to TIDAL's client once signed in (`None`: the file waits for the next
    /// start).
    pub async fn startup(
        &self,
        client: impl Future<Output = Option<TidalClient>>,
        show_devices: bool,
    ) {
        let shared = &self.shared;
        if !shared.records.store().exists() {
            return;
        }
        let records = shared.records.clone();
        let Some(Some(record)) = blocking(move || records.load()).await else {
            return;
        };
        let Some(client) = client.await else {
            tracing::info!("connect: cast.json kept for later: not signed in to TIDAL");
            return;
        };
        self.delete_leftovers(&client).await;
        if !has_cast(&record) {
            return;
        }
        if shared.casting_to(&record.device_id) {
            // Cast to again while this waited for TIDAL: that cast answers the offer.
            return;
        }
        let since = since_quit(&record);
        if !show_devices {
            // TC-D9: no socket. The device is not looked for, and its queue goes.
            self.drop_startup_cast(&client, &record).await;
            return;
        }
        let id = DeviceId::new(record.device_id.clone());
        let target = shared
            .finder
            .find(vec![id.clone()], BROWSE_TIMEOUT)
            .await
            .iter()
            .find(|device| device.id == id)
            .and_then(Target::from_device);
        let Some(target) = target else {
            shared.log.record(CastEvent::Reattach {
                found: ReattachFound::Gone,
                progress_ms: 0,
                since_quit_s: since,
            });
            self.drop_startup_cast(&client, &record).await;
            return;
        };
        let name = super::clean_name(&target.name);
        {
            let mut slot = shared.slot.lock().unwrap();
            // Cast to again while this waited: that cast answers the offer (its start
            // moves the old queue to the leftovers).
            if slot
                .active
                .as_ref()
                .is_some_and(|a| a.device.id == record.device_id)
            {
                return;
            }
            slot.offer = Some(Offer { record, target });
        }
        if let Some(ui) = shared.ui() {
            ui.reattach_offer(&name);
        }
    }

    /// `cast_reattach`: the banner's *Reconnect* (`true`) or *Stop it*.
    pub async fn reattach(&self, ctx: CastContext, reconnect: bool) -> Result<(), String> {
        let shared = &self.shared;
        let offer = shared.slot.lock().unwrap().offer.take();
        let Some(offer) = offer else {
            return Ok(());
        };
        let put_back = |offer: Offer, error: String| {
            shared.slot.lock().unwrap().offer = Some(offer);
            Err(error)
        };
        if shared.casting_to(&offer.record.device_id) {
            // A rejoin (even *Stop it*'s) would end the cast running on it now.
            return put_back(offer, fail("already_casting", "a cast is running"));
        }
        let Some(client) = ctx.client.clone() else {
            return put_back(offer, fail("signed_out", "not signed in to TIDAL"));
        };
        if !reconnect {
            return self.stop_offered(client, ctx.quality, offer).await;
        }
        if !ctx.show_devices {
            return put_back(offer, fail("devices_off", "Show Connect devices is off"));
        }
        let Some(engine) = ctx.engine.clone() else {
            return put_back(offer, fail("failed", "playback is not ready"));
        };
        if !engine.state().queue.iter().any(is_castable) {
            return put_back(
                offer,
                fail("nothing_to_cast", "the queue has no TIDAL track"),
            );
        }
        let device = CastTargetDto {
            id: offer.record.device_id.clone(),
            name: super::clean_name(&offer.target.name),
        };
        let gen = match shared.begin(device.clone(), engine.clone()) {
            Ok(gen) => gen,
            Err(e) => return put_back(offer, e),
        };
        let result = self
            .rejoin(gen, client, ctx.quality, engine, offer, device)
            .await;
        if result.is_err() {
            shared.abandon(gen);
        }
        result
    }

    async fn rejoin(
        &self,
        gen: u64,
        client: TidalClient,
        quality: Quality,
        engine: Engine,
        offer: Offer,
        device: CastTargetDto,
    ) -> Result<(), String> {
        let shared = &self.shared;
        let since = since_quit(&offer.record);
        let (sender, receiver) = report_channel();
        let found = oxitide_connect::reattach(
            offer.target.clone(),
            client.clone(),
            quality,
            saved(&offer.record),
            sender,
            shared.options.clone(),
        )
        .await;
        match found {
            Ok(Reattached::Rejoined {
                renderer,
                state,
                progress_ms,
            }) => {
                shared.log.record(CastEvent::Reattach {
                    found: reattach_found(state),
                    progress_ms: progress_ms.unwrap_or(0),
                    since_quit_s: since,
                });
                self.install(
                    gen,
                    Arc::new(renderer),
                    engine,
                    receiver,
                    device,
                    StartedBy::Desktop,
                )
                .await
            }
            Ok(Reattached::Stopped) => {
                shared.log.record(CastEvent::Reattach {
                    found: ReattachFound::Stopped,
                    progress_ms: 0,
                    since_quit_s: since,
                });
                self.drop_startup_cast(&client, &offer.record).await;
                Err(fail("failed", "the device's session is over"))
            }
            Ok(Reattached::QueueGone) => {
                shared.log.record(CastEvent::Reattach {
                    found: ReattachFound::Gone,
                    progress_ms: 0,
                    since_quit_s: since,
                });
                let records = shared.records.clone();
                blocking(move || records.drop_startup(false)).await;
                Err(fail("failed", "the cast's queue is gone"))
            }
            // The device answered the browse moments ago and may still be playing the
            // queue: the offer and the record stay, for another try or *Stop it*.
            Err(e) => {
                shared.slot.lock().unwrap().offer = Some(offer);
                Err(fail(e.code(), &e))
            }
        }
    }

    /// *Stop it*: rejoin only to end the session (`endSession`, the queue `DELETE`).
    async fn stop_offered(
        &self,
        client: TidalClient,
        quality: Quality,
        offer: Offer,
    ) -> Result<(), String> {
        let shared = &self.shared;
        let since = since_quit(&offer.record);
        let (sender, _receiver) = report_channel();
        let found = oxitide_connect::reattach(
            offer.target.clone(),
            client.clone(),
            quality,
            saved(&offer.record),
            sender,
            shared.options.clone(),
        )
        .await;
        let result = match found {
            Ok(Reattached::Rejoined {
                renderer,
                state,
                progress_ms,
            }) => {
                shared.log.record(CastEvent::Reattach {
                    found: reattach_found(state),
                    progress_ms: progress_ms.unwrap_or(0),
                    since_quit_s: since,
                });
                let notes = renderer.take_notes();
                let _ = renderer.stop(false);
                let (left, done) = drain_stop(shared, notes).await;
                drop(renderer);
                let queue = offer.record.queue_id.clone();
                let ours_left = !done || left.iter().any(|id| Some(id) == queue.as_ref());
                let records = shared.records.clone();
                blocking(move || records.drop_startup(ours_left)).await;
                Ok(())
            }
            Ok(Reattached::Stopped) => {
                shared.log.record(CastEvent::Reattach {
                    found: ReattachFound::Stopped,
                    progress_ms: 0,
                    since_quit_s: since,
                });
                self.drop_startup_cast(&client, &offer.record).await;
                Ok(())
            }
            Ok(Reattached::QueueGone) => {
                shared.log.record(CastEvent::Reattach {
                    found: ReattachFound::Gone,
                    progress_ms: 0,
                    since_quit_s: since,
                });
                let records = shared.records.clone();
                blocking(move || records.drop_startup(false)).await;
                Ok(())
            }
            Err(e) => {
                self.drop_startup_cast(&client, &offer.record).await;
                Err(fail(e.code(), &e))
            }
        };
        shared.log.record(CastEvent::CastStopped {
            reason: StopReason::User,
        });
        result
    }

    /// The startup record's queue goes (best effort) and the record with it.
    async fn drop_startup_cast(&self, client: &TidalClient, record: &CastRecord) {
        let deleted = match &record.queue_id {
            Some(id) => {
                delete_queue(
                    client,
                    &QueueToDelete {
                        id: id.clone(),
                        etag: record.etag.clone(),
                    },
                )
                .await
            }
            None => true,
        };
        let records = self.shared.records.clone();
        blocking(move || records.drop_startup(!deleted)).await;
    }

    async fn delete_leftovers(&self, client: &TidalClient) {
        let leftovers = self.shared.records.leftovers();
        let mut deleted = Vec::new();
        for queue in &leftovers {
            if delete_queue(client, queue).await {
                deleted.push(queue.id.clone());
            }
        }
        if deleted.len() < leftovers.len() {
            tracing::info!(
                left = leftovers.len() - deleted.len(),
                "connect: cloud queues still to delete"
            );
        }
        let records = self.shared.records.clone();
        blocking(move || records.deleted(&deleted)).await;
    }
}

impl Shared {
    fn ui(&self) -> Option<Arc<dyn CastUi>> {
        self.ui.read().unwrap().clone()
    }

    fn status(&self, notice: Option<CastNoticeDto>) -> CastStatusDto {
        let slot = self.slot.lock().unwrap();
        let (phase, device) = match &slot.active {
            Some(active) => (active.phase, Some(active.device.clone())),
            None => (CastPhaseDto::Idle, None),
        };
        CastStatusDto {
            phase,
            device,
            notice,
            reattach_offer: slot
                .offer
                .as_ref()
                .map(|offer| super::clean_name(&offer.target.name)),
        }
    }

    fn emit(&self, notice: Option<CastNoticeDto>) {
        let status = self.status(notice);
        if let Some(ui) = self.ui() {
            ui.status(&status);
        }
    }

    /// A new cast in the slot, connecting; `already_casting` while one runs.
    fn begin(&self, device: CastTargetDto, engine: Engine) -> Result<u64, String> {
        let gen = self.next_gen.fetch_add(1, Ordering::SeqCst);
        {
            let mut slot = self.slot.lock().unwrap();
            if slot.active.is_some() {
                return Err(fail("already_casting", "a cast is running"));
            }
            slot.active = Some(Active {
                gen,
                device,
                phase: CastPhaseDto::Connecting,
                renderer: None,
                engine,
                watcher: None,
                cancelled: false,
            });
        }
        self.emit(None);
        Ok(gen)
    }

    /// The browse answered with the device's own name.
    fn rename(&self, gen: u64, name: &str) {
        let changed = {
            let mut slot = self.slot.lock().unwrap();
            match slot.active.as_mut().filter(|a| a.gen == gen) {
                Some(active) if active.device.name != name => {
                    active.device.name = name.to_string();
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.emit(None);
        }
    }

    fn cancelled(&self, gen: u64) -> bool {
        let slot = self.slot.lock().unwrap();
        !slot
            .active
            .as_ref()
            .is_some_and(|a| a.gen == gen && !a.cancelled)
    }

    /// The engine casts to `renderer`: the slot holds it and the watcher's stop channel.
    /// `None` when the cast was stopped while it connected.
    fn attach(
        &self,
        gen: u64,
        renderer: Arc<ConnectRenderer>,
    ) -> Option<mpsc::UnboundedReceiver<Stopping>> {
        let mut slot = self.slot.lock().unwrap();
        let active = slot
            .active
            .as_mut()
            .filter(|a| a.gen == gen && !a.cancelled)?;
        let (tx, rx) = mpsc::unbounded_channel();
        active.renderer = Some(renderer);
        active.watcher = Some(tx);
        Some(rx)
    }

    /// Cast `gen` did not start (or was dropped while connecting): the slot frees.
    fn abandon(&self, gen: u64) {
        if self.end_active(gen).is_some() {
            self.emit(None);
        }
    }

    /// Takes cast `gen` out of the slot; dropped by the caller, after the lock.
    fn end_active(&self, gen: u64) -> Option<Active> {
        let mut slot = self.slot.lock().unwrap();
        if slot.active.as_ref().is_some_and(|a| a.gen == gen) {
            slot.active.take()
        } else {
            None
        }
    }

    fn set_phase(&self, gen: u64, phase: CastPhaseDto) {
        let changed = {
            let mut slot = self.slot.lock().unwrap();
            match slot.active.as_mut().filter(|a| a.gen == gen) {
                Some(active) if active.phase != phase && active.phase != CastPhaseDto::Stopping => {
                    active.phase = phase;
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.emit(None);
        }
    }

    fn device_name(&self, gen: u64) -> Option<String> {
        let slot = self.slot.lock().unwrap();
        slot.active
            .as_ref()
            .filter(|a| a.gen == gen)
            .map(|a| a.device.name.clone())
    }

    /// An end nobody asked for: hand back as a stop does, then the reason's notice. `false`
    /// (and nothing done) when a stop or an exit already has cast `gen`: the engine may be
    /// another cast's by now, and the stop says what happened.
    fn end_unasked(&self, gen: u64, engine: &Engine, reason: EndReason) -> bool {
        let removed = {
            let mut slot = self.slot.lock().unwrap();
            if slot
                .active
                .as_ref()
                .is_some_and(|a| a.gen == gen && a.phase != CastPhaseDto::Stopping)
            {
                slot.active.take()
            } else {
                None
            }
        };
        let Some(removed) = removed else {
            return false;
        };
        let _ = engine.stop_render(false);
        let device_name = removed.device.name.clone();
        drop(removed);
        self.log.record(CastEvent::CastStopped {
            reason: stop_reason(reason),
        });
        tracing::info!(reason = reason.code(), "connect: the cast ended");
        self.emit(notice_code(reason).map(|code| CastNoticeDto {
            code,
            device_name,
            count: None,
        }));
        if reason == EndReason::SignedOut {
            if let Some(ui) = self.ui() {
                ui.signed_out();
            }
        }
        true
    }

    /// Cast `gen` is still the slot's and nobody stopped it.
    fn live(&self, gen: u64) -> bool {
        let slot = self.slot.lock().unwrap();
        slot.active
            .as_ref()
            .is_some_and(|a| a.gen == gen && !a.cancelled && a.phase != CastPhaseDto::Stopping)
    }

    /// Whether a cast to `device_id` is in the slot (connecting or casting).
    fn casting_to(&self, device_id: &str) -> bool {
        let slot = self.slot.lock().unwrap();
        slot.active
            .as_ref()
            .is_some_and(|a| a.device.id == device_id && a.phase != CastPhaseDto::Stopping)
    }

    /// The startup offer, if it is for `device_id`; dropped by the caller, after the lock.
    fn take_offer_for(&self, device_id: &str) -> Option<Offer> {
        let mut slot = self.slot.lock().unwrap();
        if slot
            .offer
            .as_ref()
            .is_some_and(|offer| offer.record.device_id == device_id)
        {
            slot.offer.take()
        } else {
            None
        }
    }

    async fn note(&self, gen: u64, note: CastNote) {
        let event = match note {
            CastNote::CommandFailed { command, code } => {
                Some(CastEvent::CommandFailed { command, code })
            }
            CastNote::ServerError { kind, error } => Some(CastEvent::ServerError {
                kind: match kind {
                    oxitide_connect::ServerErrorKind::Content => ServerErrorKind::Content,
                    oxitide_connect::ServerErrorKind::Queue => ServerErrorKind::Queue,
                },
                error_code: error.error_code,
                status: error.status,
                sub_status: error.sub_status,
            }),
            CastNote::SocketLost => Some(CastEvent::SocketLost),
            CastNote::Reconnect {
                attempt,
                ok,
                joined,
            } => Some(CastEvent::Reconnect {
                attempt,
                ok,
                joined,
            }),
            CastNote::TokenRenewed { next_state } => Some(CastEvent::TokenRenewed {
                next_state: next_state.map_or(NextState::NoReport, NextState::from),
            }),
            CastNote::VolumeReported { .. } => None,
            CastNote::LocalSkipped { count } => {
                if count > 0 {
                    if let Some(device_name) = self.device_name(gen) {
                        self.emit(Some(CastNoticeDto {
                            code: "local_skipped",
                            device_name,
                            count: Some(count as u64),
                        }));
                    }
                }
                None
            }
            CastNote::QueueLeft(queue) => {
                let records = self.records.clone();
                blocking(move || records.add_leftover(left_queue(queue))).await;
                None
            }
        };
        if let Some(event) = event {
            self.log.record(event);
        }
    }
}

/// The watcher of cast `gen` (see the module doc). Holds the renderer until the adapter's
/// stop work is done.
async fn watch(
    shared: Arc<Shared>,
    gen: u64,
    renderer: Arc<ConnectRenderer>,
    engine: Engine,
    mut stops: mpsc::UnboundedReceiver<Stopping>,
    first: Option<Stopping>,
) {
    let mut phase = renderer.phase();
    let mut snapshot = renderer.snapshot();
    let mut notes = renderer.take_notes();
    let mut stop_by: Option<Instant> = first.as_ref().map(|_| Instant::now() + STOP_WAIT);
    let mut stopping: Option<Stopping> = first;
    let mut dirty_at: Option<Instant> = None;
    let (mut phase_open, mut snapshot_open, mut stops_open) = (true, true, true);
    snapshot.borrow_and_update();
    // An end that came before the watcher did.
    let early = *phase.borrow_and_update();
    if let (None, CastPhase::Ended(reason)) = (&stopping, early) {
        if !matches!(reason, EndReason::Stopped | EndReason::LeftPlaying) {
            stopping = Some(match stops.try_recv() {
                Ok(stop) => stop,
                Err(_) => end_or_stop(&shared, gen, &engine, reason, &mut stops),
            });
            stop_by = Some(Instant::now() + STOP_WAIT);
        }
    }
    let mut timed_out = false;
    loop {
        tokio::select! {
            changed = phase.changed(), if phase_open && stopping.is_none() => {
                // A stop that was asked for is told before the phase moves.
                if let Ok(stop) = stops.try_recv() {
                    stopping = Some(stop);
                    stop_by = Some(Instant::now() + STOP_WAIT);
                    continue;
                }
                let now = match changed {
                    Ok(()) => *phase.borrow_and_update(),
                    Err(_) => {
                        phase_open = false;
                        CastPhase::Ended(EndReason::Lost)
                    }
                };
                match now {
                    CastPhase::Reconnecting { .. } => {
                        shared.set_phase(gen, CastPhaseDto::Reconnecting);
                    }
                    CastPhase::Casting => shared.set_phase(gen, CastPhaseDto::Casting),
                    CastPhase::Loading => {}
                    // Only `stop` and `end_now` end this way; their message follows.
                    CastPhase::Ended(EndReason::Stopped | EndReason::LeftPlaying) => {}
                    CastPhase::Ended(reason) => {
                        stopping = Some(end_or_stop(&shared, gen, &engine, reason, &mut stops));
                        stop_by = Some(Instant::now() + STOP_WAIT);
                    }
                }
            }
            stop = stops.recv(), if stops_open && stopping.is_none() => match stop {
                Some(stop) => {
                    stopping = Some(stop);
                    stop_by = Some(Instant::now() + STOP_WAIT);
                }
                None => stops_open = false,
            },
            note = next_note(&mut notes), if notes.is_some() => match note {
                Some(note) => shared.note(gen, note).await,
                // The adapter is done: its stop work too.
                None => {
                    notes = None;
                    if stopping.is_some() {
                        break;
                    }
                }
            },
            changed = snapshot.changed(), if snapshot_open => match changed {
                Ok(()) => {
                    dirty_at.get_or_insert(Instant::now() + SNAPSHOT_DEBOUNCE);
                }
                Err(_) => snapshot_open = false,
            },
            _ = sleep_until(dirty_at), if dirty_at.is_some() => {
                dirty_at = None;
                let current = snapshot.borrow_and_update().clone();
                let records = shared.records.clone();
                blocking(move || records.update(gen, |record| apply_snapshot(record, &current)))
                    .await;
            }
            _ = sleep_until(stop_by), if stop_by.is_some() => {
                timed_out = true;
                break;
            }
        }
        if stopping.is_some() && notes.is_none() {
            break;
        }
    }
    let keep = stopping.as_ref().is_some_and(|stop| stop.keep);
    let records = shared.records.clone();
    blocking(move || records.finish(gen, keep, timed_out && !keep)).await;
    drop(renderer);
}

/// An end nobody asked for, unless a stop got there first: then the stop's own message
/// (sent before it took the cast) says what it was.
fn end_or_stop(
    shared: &Shared,
    gen: u64,
    engine: &Engine,
    reason: EndReason,
    stops: &mut mpsc::UnboundedReceiver<Stopping>,
) -> Stopping {
    if shared.end_unasked(gen, engine, reason) {
        return Stopping { keep: false };
    }
    stops.try_recv().unwrap_or(Stopping { keep: false })
}

async fn next_note(notes: &mut Option<mpsc::UnboundedReceiver<CastNote>>) -> Option<CastNote> {
    match notes.as_mut() {
        Some(notes) => notes.recv().await,
        None => std::future::pending().await,
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Waits (at most `STOP_WAIT`) for a stopped renderer's notes to close; the ids of the
/// queues it could not delete, and whether it finished in time.
async fn drain_stop(
    shared: &Shared,
    notes: Option<mpsc::UnboundedReceiver<CastNote>>,
) -> (Vec<String>, bool) {
    let Some(mut notes) = notes else {
        return (Vec::new(), false);
    };
    let mut left = Vec::new();
    let done = tokio::time::timeout(STOP_WAIT, async {
        while let Some(note) = notes.recv().await {
            if let CastNote::QueueLeft(queue) = note {
                left.push(queue.queue_id.clone());
                let records = shared.records.clone();
                blocking(move || records.add_leftover(left_queue(queue))).await;
            }
        }
    })
    .await
    .is_ok();
    (left, done)
}

/// Runs a small file write off the async workers; `None` if the blocking task failed.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// Deletes a cloud queue (reading its ETag first when none is known). A queue that is
/// already gone counts as deleted, and so does one behind a base TIDAL changed (§5.7).
async fn delete_queue(client: &TidalClient, queue: &QueueToDelete) -> bool {
    use oxitide_tidal::Error as E;
    let queues = client.connect_queues();
    let mut etag = queue.etag.clone().map(ETag::new);
    for _ in 0..2 {
        let tag = match etag.take() {
            Some(tag) => tag,
            None => match queues.get(&queue.id).await {
                Ok((_, tag)) => tag,
                Err(E::NotFound(_) | E::ConnectChanged { .. }) => return true,
                Err(_) => return false,
            },
        };
        match queues.delete(&queue.id, &tag).await {
            Ok(()) | Err(E::NotFound(_) | E::ConnectChanged { .. }) => return true,
            // A newer ETag: read it and try once more.
            Err(E::QueueStale) => continue,
            Err(_) => return false,
        }
    }
    false
}

fn left_queue(queue: oxitide_connect::LeftQueue) -> QueueToDelete {
    QueueToDelete {
        id: queue.queue_id,
        etag: queue.etag.map(|etag| etag.as_str().to_string()),
    }
}

fn saved(record: &CastRecord) -> SavedCast {
    SavedCast {
        queue_id: record.queue_id.clone().unwrap_or_default(),
        etag: record.etag.clone(),
    }
}

fn since_quit(record: &CastRecord) -> u64 {
    (super::now_unix() - record.written_at).max(0) as u64
}

fn reattach_found(state: PlayerState) -> ReattachFound {
    match state {
        PlayerState::Playing | PlayerState::Buffering => ReattachFound::Playing,
        PlayerState::Paused => ReattachFound::Paused,
        PlayerState::Idle | PlayerState::Stopped => ReattachFound::Stopped,
        PlayerState::Unknown => ReattachFound::Unknown,
    }
}

fn record_from(snapshot: &CastSnapshot, device: &CastTargetDto) -> CastRecord {
    let mut record = CastRecord {
        device_id: device.id.clone(),
        device_name: device.name.clone(),
        session_id: String::new(),
        queue_id: None,
        etag: None,
        queue_rev: 0,
        queues_to_delete: Vec::new(),
        written_at: 0,
    };
    apply_snapshot(&mut record, snapshot);
    record
}

fn apply_snapshot(record: &mut CastRecord, snapshot: &CastSnapshot) {
    if let Some(id) = &snapshot.device_id {
        record.device_id = id.as_str().to_string();
    }
    record.session_id = snapshot.session_id.as_str().to_string();
    if snapshot.queue_id.is_some() {
        record.queue_id = snapshot.queue_id.clone();
        record.etag = snapshot.etag.as_ref().map(|e| e.as_str().to_string());
    }
    record.queue_rev = snapshot.queue_rev;
}

fn stop_reason(reason: EndReason) -> StopReason {
    match reason {
        EndReason::Stopped => StopReason::User,
        EndReason::LeftPlaying => StopReason::LeftPlaying,
        EndReason::DeviceEnded => StopReason::DeviceEnded,
        EndReason::Lost => StopReason::Lost,
        EndReason::CertificateRejected => StopReason::CertificateRejected,
        EndReason::SignedOut => StopReason::SignedOut,
        EndReason::ServerError => StopReason::ServerError,
        EndReason::LoadFailed => StopReason::LoadFailed,
        EndReason::ConnectChanged => StopReason::ConnectChanged,
    }
}

/// The notice an unasked end raises. The device ending the session itself (its own app
/// or button) is a stop someone asked for at the device: no notice.
fn notice_code(reason: EndReason) -> Option<&'static str> {
    match reason {
        EndReason::Stopped | EndReason::LeftPlaying | EndReason::DeviceEnded => None,
        EndReason::Lost
        | EndReason::CertificateRejected
        | EndReason::SignedOut
        | EndReason::ServerError
        | EndReason::LoadFailed
        | EndReason::ConnectChanged => Some(reason.code()),
    }
}

#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
