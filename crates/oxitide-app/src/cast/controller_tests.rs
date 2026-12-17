//! The app's cast against T62's adapter, T56's fake receiver (`127.0.0.1`, a test CA through
//! `oxitide-connect`'s `test-support`) and a fake cloud queue on wiremock. Never live TIDAL,
//! never multicast: the browse is a [`Finder`] that answers from a list.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxitide_audio::engine::{Engine, EngineCmd};
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_connect::testing::{Certs, FakeReceiver, FAKE_TOKEN, FAKE_USER};
use oxitide_connect::{CastOptions, Device, DeviceId, Locator, SessionOptions, Timing};
use oxitide_core::{Quality, TrackRef};
use oxitide_tidal::auth::SessionInfo;
use oxitide_tidal::token_store::{MemoryStore, TokenSet};
use oxitide_tidal::TidalClient;
use serde_json::{json, Value};
use wiremock::matchers::path_regex;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::*;
use crate::cast::known::KnownDevices;
use crate::cast::log::{CastEvent, CastLog, ReattachFound, StartedBy, StopReason};
use crate::cast::store::{CastRecord, CastStore, QueueToDelete};
use crate::cast::tests::temp_dir;
use crate::config::ConnectOnQuit;

const DEVICE: &str = "fake-device-0001";
const NAME: &str = "Fake Living Room";

// ---- a fake cloud queue (wiremock) ----

#[derive(Default)]
struct CloudState {
    /// id -> (items as (item id, media id), etag)
    queues: HashMap<String, (Vec<(String, String)>, u64)>,
    next: u64,
    deletes: Vec<String>,
    delete_delay: Option<Duration>,
    /// Queues whose `DELETE` answers 500.
    failing: Vec<String>,
}

#[derive(Clone, Default)]
struct Cloud(Arc<Mutex<CloudState>>);

impl Cloud {
    fn queue_ids(&self) -> Vec<String> {
        self.0.lock().unwrap().queues.keys().cloned().collect()
    }

    fn deletes(&self) -> Vec<String> {
        self.0.lock().unwrap().deletes.clone()
    }

    /// A queue made outside the cast (one a quit left behind).
    fn add(&self, id: &str, media: &[u64]) {
        let mut s = self.0.lock().unwrap();
        let items = media
            .iter()
            .enumerate()
            .map(|(n, m)| (format!("{id}-item-{n}"), m.to_string()))
            .collect();
        s.queues.insert(id.to_string(), (items, 1));
    }
}

fn etag(n: u64) -> String {
    format!("\"e{n}\"")
}

fn item_json(id: &str, media: &str) -> Value {
    json!({"id": id, "media_id": media, "type": "track", "properties": {"active": "false"}})
}

impl Respond for Cloud {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let mut s = self.0.lock().unwrap();
        let path = req
            .url
            .path()
            .trim_start_matches("/connectqueue/v1/")
            .to_string();
        let parts: Vec<&str> = path.split('/').collect();
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        let gone = || {
            ResponseTemplate::new(404)
                .set_body_json(json!({"status": 404, "userMessage": "queue_not_found"}))
        };
        match (req.method.as_str(), parts.as_slice()) {
            ("POST", ["queues"]) => {
                s.next += 1;
                let id = format!("00000000-0000-4000-8000-0000000c{:04}", s.next);
                let mut items = Vec::new();
                for item in body["items"].as_array().cloned().unwrap_or_default() {
                    s.next += 1;
                    items.push((
                        format!("00000000-0000-4000-8000-0000000b{:04}", s.next),
                        item["media_id"].as_str().unwrap().to_string(),
                    ));
                }
                let listed: Vec<Value> = items.iter().map(|(i, m)| item_json(i, m)).collect();
                s.queues.insert(id.clone(), (items, 1));
                ResponseTemplate::new(201)
                    .insert_header("etag", etag(1).as_str())
                    .set_body_json(
                        json!({"id": id, "items": listed, "repeat_mode": "off", "shuffled": false}),
                    )
            }
            ("GET", ["queues", id]) => match s.queues.get(*id) {
                Some((_, tag)) => ResponseTemplate::new(200)
                    .insert_header("etag", etag(*tag).as_str())
                    .set_body_json(
                        json!({"id": id, "items": [], "repeat_mode": "off", "shuffled": false}),
                    ),
                None => gone(),
            },
            ("GET", ["queues", id, "items"]) => match s.queues.get(*id) {
                Some((items, tag)) => {
                    let listed: Vec<Value> = items.iter().map(|(i, m)| item_json(i, m)).collect();
                    ResponseTemplate::new(200)
                        .insert_header("etag", etag(*tag).as_str())
                        .set_body_json(json!({"items": listed, "total": items.len()}))
                }
                None => gone(),
            },
            ("PUT" | "PATCH", ["queues", id, "items"]) | ("DELETE", ["queues", id, "items", _]) => {
                match s.queues.get_mut(*id) {
                    Some((_, tag)) => {
                        *tag += 1;
                        ResponseTemplate::new(200)
                            .insert_header("etag", etag(*tag).as_str())
                            .set_body_json(json!({"items": []}))
                    }
                    None => gone(),
                }
            }
            ("DELETE", ["queues", id]) => {
                s.deletes.push(id.to_string());
                if s.failing.iter().any(|f| f == id) {
                    return ResponseTemplate::new(500);
                }
                let delay = s.delete_delay;
                if !s.queues.contains_key(*id) {
                    return gone();
                }
                match delay {
                    Some(delay) => ResponseTemplate::new(204).set_delay(delay),
                    None => {
                        s.queues.remove(*id);
                        ResponseTemplate::new(204)
                    }
                }
            }
            _ => ResponseTemplate::new(400),
        }
    }
}

// ---- seams ----

/// Answers a browse from a list of devices it "sees"; counts browses.
#[derive(Default)]
struct FakeFinder {
    devices: Mutex<Vec<Device>>,
    browses: AtomicUsize,
    /// How long a browse takes (none: it answers at once).
    delay: Mutex<Option<Duration>>,
}

impl Finder for FakeFinder {
    fn find(&self, ids: Vec<DeviceId>, _timeout: Duration) -> BoxFuture<Vec<Device>> {
        self.browses.fetch_add(1, Ordering::SeqCst);
        let seen: Vec<Device> = self
            .devices
            .lock()
            .unwrap()
            .iter()
            .filter(|d| ids.contains(&d.id))
            .cloned()
            .collect();
        let delay = *self.delay.lock().unwrap();
        Box::pin(async move {
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            seen
        })
    }
}

#[derive(Default)]
struct Ui {
    statuses: Mutex<Vec<CastStatusDto>>,
    offers: Mutex<Vec<String>>,
    asks: Mutex<Vec<String>>,
    signed_out: AtomicUsize,
}

impl CastUi for Ui {
    fn status(&self, status: &CastStatusDto) {
        self.statuses.lock().unwrap().push(status.clone());
    }
    fn reattach_offer(&self, device_name: &str) {
        self.offers.lock().unwrap().push(device_name.into());
    }
    fn quit_ask(&self, device_name: &str) {
        self.asks.lock().unwrap().push(device_name.into());
    }
    fn signed_out(&self) {
        self.signed_out.fetch_add(1, Ordering::SeqCst);
    }
}

impl Ui {
    fn notices(&self) -> Vec<&'static str> {
        self.statuses
            .lock()
            .unwrap()
            .iter()
            .filter_map(|s| s.notice.as_ref().map(|n| n.code))
            .collect()
    }

    fn last(&self) -> CastStatusDto {
        self.statuses.lock().unwrap().last().cloned().unwrap()
    }

    fn phases(&self) -> Vec<CastPhaseDto> {
        self.statuses
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.phase)
            .collect()
    }
}

// ---- the rig ----

/// Every track is unavailable, so the PC skips on at once; it records what it was asked
/// for, which is what the PC tried to play (`state` events may merge a skipped item away).
#[derive(Clone, Default)]
struct Silent(Arc<Mutex<Vec<TrackRef>>>);

impl Silent {
    fn resolved(&self) -> Vec<TrackRef> {
        self.0.lock().unwrap().clone()
    }
}

impl oxitide_core::Playback for Silent {
    fn resolve(
        &self,
        track: &TrackRef,
        _quality: Quality,
    ) -> Result<oxitide_core::Resolved, oxitide_core::SourceError> {
        self.0.lock().unwrap().push(track.clone());
        Err(oxitide_core::SourceError::Unavailable(format!(
            "silent: {track}"
        )))
    }
}

fn item(track: TrackRef) -> QueueItem {
    QueueItem {
        title: format!("Track {track}"),
        track_id: track,
        artist: "Artist".into(),
        album: "Album".into(),
        duration_secs: 200,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

fn tidal(ids: &[u64]) -> Vec<QueueItem> {
    ids.iter().map(|id| item(TrackRef::tidal(*id))).collect()
}

struct Rig {
    dir: std::path::PathBuf,
    certs: Certs,
    fake: FakeReceiver,
    _server: MockServer,
    cloud: Cloud,
    client: TidalClient,
    engine: Engine,
    silent: Silent,
    finder: Arc<FakeFinder>,
    ui: Arc<Ui>,
    known: Arc<KnownDevices>,
    log: Arc<CastLog>,
    store: Arc<CastStore>,
    controller: Controller,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn timing() -> Timing {
    Timing {
        connect_timeout: Duration::from_secs(5),
        start_timeout: Duration::from_secs(5),
        command_timeout: Duration::from_secs(5),
        ping_every: Duration::from_secs(60),
        pong_timeout: Duration::from_secs(60),
        reconnect_backoff: vec![
            Duration::from_millis(10),
            Duration::from_millis(20),
            Duration::from_millis(30),
        ],
        end_timeout: Duration::from_secs(2),
    }
}

fn options(certs: &Certs) -> CastOptions {
    CastOptions {
        session: SessionOptions::trusting_test_ca(timing(), &certs.ca),
        play_fallback: Duration::from_millis(300),
        coalesce: Duration::from_millis(30),
        coalesce_max: Duration::from_millis(300),
        relocate_for: Duration::from_millis(50),
        status_wait: Duration::from_millis(300),
        retire_after: Duration::from_millis(10),
        min_refresh_gap: Duration::ZERO,
        locator: Locator::new(|_, _| Box::pin(async { None })),
        ..CastOptions::default()
    }
}

fn now_unix() -> i64 {
    crate::cast::now_unix()
}

async fn rig() -> Rig {
    let dir = temp_dir("controller");
    let certs = Certs::generate();
    let fake = FakeReceiver::start(&certs.leaf, &certs.leaf_key).await;
    let server = MockServer::start().await;
    let cloud = Cloud::default();
    Mock::given(path_regex("^/connectqueue/v1/.*"))
        .respond_with(cloud.clone())
        .mount(&server)
        .await;
    let client = TidalClient::new(
        reqwest::Client::new(),
        server.uri(),
        format!("{}/token", server.uri()),
        SessionInfo {
            session_id: "s".into(),
            country_code: "GR".into(),
            user_id: FAKE_USER.parse().unwrap(),
        },
        TokenSet {
            access_token: FAKE_TOKEN.into(),
            refresh_token: Some("rt".into()),
            token_type: "Bearer".into(),
            expires_at: Some(now_unix() + 3_600),
        },
        Arc::new(MemoryStore::default()),
    );
    let silent = Silent::default();
    let engine = Engine::new(
        Arc::new(silent.clone()),
        || Arc::new(oxitide_audio::fetch::HttpFetcher::default()),
        Box::new(oxitide_audio::output::NullOutput::new()),
        Quality::High,
        oxitide_audio::cache::DiskCache::new(dir.join("cache"), 1 << 20),
        true,
    );
    let finder = Arc::new(FakeFinder::default());
    finder.devices.lock().unwrap().push(Device {
        id: DeviceId::new(DEVICE),
        name: NAME.into(),
        model: None,
        version: None,
        addrs: vec![*fake.addr.ip()],
        port: fake.addr.port(),
    });
    let known = Arc::new(KnownDevices::with_path(Some(dir.join("cast_devices.json"))));
    let log = Arc::new(CastLog::with_path(Some(dir.join("cast.jsonl"))));
    log.set_enabled(true);
    let store = Arc::new(CastStore::with_path(Some(dir.join("cast.json"))));
    let controller = Controller::with_parts(
        known.clone(),
        log.clone(),
        store.clone(),
        finder.clone(),
        options(&certs),
    );
    let ui = Arc::new(Ui::default());
    controller.set_ui(ui.clone());
    Rig {
        dir,
        certs,
        fake,
        _server: server,
        cloud,
        client,
        engine,
        silent,
        finder,
        ui,
        known,
        log,
        store,
        controller,
    }
}

impl Rig {
    fn ctx(&self) -> CastContext {
        CastContext {
            engine: Some(self.engine.clone()),
            client: Some(self.client.clone()),
            show_devices: true,
            quality: Quality::Lossless,
        }
    }

    /// A paused queue, as a restored session leaves it.
    fn queue(&self, items: Vec<QueueItem>) {
        self.engine
            .handle(EngineCmd::RestoreSession {
                items,
                start: 0,
                position_ms: 0,
                shuffle: false,
                repeat: RepeatMode::Off,
            })
            .unwrap();
    }

    async fn cast(&self) {
        self.queue(tidal(&[1, 2, 3]));
        self.controller
            .cast_to(self.ctx(), DEVICE.into(), None, StartedBy::Desktop)
            .await
            .expect("the cast starts");
    }

    fn events(&self) -> Vec<CastEvent<String>> {
        self.log.entries().into_iter().map(|e| e.event).collect()
    }
}

async fn eventually(what: &str, check: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn code(result: Result<(), String>) -> String {
    result
        .unwrap_err()
        .split(':')
        .next()
        .unwrap()
        .trim()
        .to_string()
}

// ---- cast_to ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cast_to_refuses_before_touching_the_network() {
    let rig = rig().await;
    rig.queue(tidal(&[1]));
    let cast = |ctx: CastContext| {
        rig.controller
            .cast_to(ctx, DEVICE.into(), None, StartedBy::Desktop)
    };

    let off = CastContext {
        show_devices: false,
        ..rig.ctx()
    };
    assert_eq!(code(cast(off).await), "devices_off");
    let signed_out = CastContext {
        client: None,
        ..rig.ctx()
    };
    assert_eq!(code(cast(signed_out).await), "signed_out");
    rig.queue(vec![item(TrackRef::new("local", "a").unwrap())]);
    assert_eq!(code(cast(rig.ctx()).await), "nothing_to_cast");
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0, "no browse");
    assert!(rig.ui.statuses.lock().unwrap().is_empty(), "no status");

    // Not found: one browse, the slot frees and no notice is raised.
    rig.queue(tidal(&[1]));
    rig.finder.devices.lock().unwrap().clear();
    assert_eq!(code(cast(rig.ctx()).await), "not_found");
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 1);
    assert_eq!(
        rig.ui.phases(),
        [CastPhaseDto::Connecting, CastPhaseDto::Idle]
    );
    assert!(rig.ui.notices().is_empty(), "the failure is the call's");
    assert_eq!(rig.fake.state.tcp_accepted.load(Ordering::SeqCst), 0);
    assert!(rig.engine.state().cast.is_none());
    assert!(rig.known.list().is_empty());
    assert!(!rig.store.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_certificate_that_is_not_tidals_fails_the_call_and_the_pc_keeps_the_queue() {
    let rig = rig().await;
    rig.fake
        .swap_cert(&rig.certs.rogue_leaf, &rig.certs.rogue_key);
    rig.queue(tidal(&[1, 2]));
    let result = rig
        .controller
        .cast_to(rig.ctx(), DEVICE.into(), None, StartedBy::Desktop)
        .await;
    assert_eq!(code(result), "certificate_rejected");
    assert!(rig.fake.commands().is_empty(), "nothing sent");
    assert!(rig.engine.state().cast.is_none());
    assert!(rig.ui.notices().is_empty());
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_desktop_cast_starts_records_the_device_and_a_clean_stop_cleans_up() {
    let rig = rig().await;
    rig.cast().await;

    let state = rig.engine.state();
    let cast = state.cast.as_ref().expect("the engine casts");
    assert_eq!(cast.device_name, NAME);
    assert_eq!(cast.device_id, DEVICE);
    let status = rig.controller.status();
    assert_eq!(status.phase, CastPhaseDto::Casting);
    assert_eq!(
        status.device,
        Some(CastTargetDto {
            id: DEVICE.into(),
            name: NAME.into()
        })
    );
    assert_eq!(rig.fake.count("loadCloudQueue"), 1);
    // Known from the desktop; cast.json names the device and its queue.
    assert_eq!(rig.known.list().len(), 1);
    assert_eq!(rig.known.list()[0].name, NAME);
    let record = rig.store.read().expect("cast.json written on start");
    assert_eq!(record.device_id, DEVICE);
    let queue = record.queue_id.clone().expect("the cloud queue");
    assert_eq!(rig.cloud.queue_ids(), std::slice::from_ref(&queue));
    assert!(rig.events().contains(&CastEvent::CastStarted {
        by: StartedBy::Desktop,
        device: NAME.into()
    }));
    // The device being cast to, again (T66: it was `already_casting`): nothing done.
    let statuses = rig.ui.statuses.lock().unwrap().len();
    rig.controller
        .cast_to(rig.ctx(), DEVICE.into(), None, StartedBy::Desktop)
        .await
        .expect("a no-op");
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 1, "no browse");
    assert_eq!(rig.fake.count("loadCloudQueue"), 1);
    assert_eq!(rig.ui.statuses.lock().unwrap().len(), statuses, "no status");
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Casting);

    rig.controller.stop(false, StopReason::User);
    assert!(rig.engine.state().cast.is_none(), "handed back");
    assert!(!rig.engine.state().playing, "paused on the PC");
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
    assert!(rig.ui.phases().contains(&CastPhaseDto::Stopping));
    assert!(rig.ui.notices().is_empty(), "a stop asked for");
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
    let cloud = &rig.cloud;
    eventually("the DELETE", || cloud.queue_ids().is_empty()).await;
    let store = &rig.store;
    eventually("cast.json removed", || !store.exists()).await;
    assert!(rig.events().contains(&CastEvent::stopped(StopReason::User)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_phone_casts_only_to_known_devices_with_devices_on_and_adds_none() {
    let rig = rig().await;
    rig.queue(tidal(&[1, 2]));
    // Nothing known: refused, and no browse for the list either.
    assert_eq!(
        code(
            rig.controller
                .remote_cast_to(rig.ctx(), DEVICE.into())
                .await
        ),
        "forbidden"
    );
    assert!(rig.controller.remote_devices(true).await.is_empty());
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0);
    assert!(!rig.controller.cast_available(true));

    rig.known.record_at(DEVICE, NAME, 1_700_000_000).unwrap();
    let off = CastContext {
        show_devices: false,
        ..rig.ctx()
    };
    assert_eq!(
        code(rig.controller.remote_cast_to(off, DEVICE.into()).await),
        "forbidden"
    );
    assert!(rig.controller.remote_devices(false).await.is_empty());
    assert!(!rig.controller.cast_available(false));
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0, "no socket");
    assert_eq!(
        code(
            rig.controller
                .remote_cast_to(rig.ctx(), "another-device".into())
                .await
        ),
        "forbidden"
    );

    assert!(rig.controller.cast_available(true));
    assert_eq!(
        rig.controller.remote_devices(true).await,
        [RemoteCastDevice {
            id: DEVICE.into(),
            name: NAME.into(),
            found: true
        }]
    );
    rig.controller
        .remote_cast_to(rig.ctx(), DEVICE.into())
        .await
        .expect("a known device");
    assert!(rig.engine.state().cast.is_some());
    assert_eq!(
        rig.known.list()[0].last_used,
        1_700_000_000,
        "a phone's cast never touches the known list"
    );
    assert!(rig.events().contains(&CastEvent::CastStarted {
        by: StartedBy::Phone,
        device: NAME.into()
    }));
    rig.controller.stop(false, StopReason::Phone);
    assert!(rig.engine.state().cast.is_none());
}

// ---- ends nobody asked for ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_device_hands_back_with_a_notice_and_cleans_up() {
    let rig = rig().await;
    rig.cast().await;
    let queue = rig.store.read().unwrap().queue_id.unwrap();
    rig.fake.state.refuse.store(true, Ordering::SeqCst);
    rig.fake.drop_connection();
    let engine = rig.engine.clone();
    eventually("the handback", || engine.state().cast.is_none()).await;
    let ui = &rig.ui;
    eventually("the notice", || ui.notices() == ["lost"]).await;
    let last = rig
        .ui
        .statuses
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.notice.is_some())
        .cloned()
        .unwrap();
    assert_eq!(last.phase, CastPhaseDto::Idle);
    assert_eq!(last.notice.unwrap().device_name, NAME);
    assert!(rig.ui.phases().contains(&CastPhaseDto::Reconnecting));
    assert!(!rig.engine.state().playing);
    // The adapter's stop deletes the queue; nothing is left to reattach.
    let cloud = &rig.cloud;
    eventually("the DELETE", || cloud.deletes().contains(&queue)).await;
    let store = &rig.store;
    eventually("cast.json removed", || !store.exists()).await;
    let log = &rig.log;
    eventually("the log", || {
        log.entries()
            .iter()
            .any(|e| e.event == CastEvent::stopped(StopReason::Lost))
    })
    .await;
    assert!(rig.events().contains(&CastEvent::SocketLost));
    // Spec §5.7: the cast log names the device and nothing else of it or the account.
    let file = std::fs::read_to_string(rig.dir.join("cast.jsonl")).unwrap();
    assert!(file.contains(NAME), "{file}");
    for secret in [
        DEVICE,
        FAKE_TOKEN,
        FAKE_USER,
        oxitide_connect::testing::FAKE_SESSION,
        queue.as_str(),
        "127.0.0.1",
    ] {
        assert!(!file.contains(secret), "{secret} in {file}");
    }
}

/// The owner, 2026-11-30 (T66): the device ending the session (a stop at the device, or
/// another app taking it over) raises one `device_ended` notice, and its `suspended` key
/// reaches the cast log with the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_device_ending_the_session_hands_back_with_one_notice_and_logs_suspended() {
    let rig = rig().await;
    rig.cast().await;
    rig.fake.send(
        json!({"command": "notifySessionEnded", "sessionId": oxitide_connect::testing::FAKE_SESSION, "suspended": true})
            .to_string(),
    );
    let engine = rig.engine.clone();
    eventually("the handback", || engine.state().cast.is_none()).await;
    let ui = &rig.ui;
    eventually("the notice", || ui.notices() == ["device_ended"]).await;
    let raised = rig
        .ui
        .statuses
        .lock()
        .unwrap()
        .iter()
        .find_map(|s| s.notice.clone())
        .unwrap();
    assert_eq!(raised.device_name, NAME);
    assert_eq!(rig.ui.last().phase, CastPhaseDto::Idle);
    assert!(!rig.engine.state().playing, "paused on the PC");
    let log = &rig.log;
    eventually("the log", || {
        log.entries().iter().any(|e| {
            e.event
                == CastEvent::CastStopped {
                    reason: StopReason::DeviceEnded,
                    suspended: Some(true),
                }
        })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.ui.notices(), ["device_ended"], "one notice");
}

// ---- switching devices, and a PC output picked while casting (T66) ----

const DEVICE_2: &str = "fake-device-0002";
const NAME_2: &str = "Fake Kitchen";

/// A second fake device the finder sees.
async fn second_device(rig: &Rig) -> FakeReceiver {
    let fake = FakeReceiver::start(&rig.certs.leaf, &rig.certs.leaf_key).await;
    rig.finder.devices.lock().unwrap().push(Device {
        id: DeviceId::new(DEVICE_2),
        name: NAME_2.into(),
        model: None,
        version: None,
        addrs: vec![*fake.addr.ip()],
        port: fake.addr.port(),
    });
    fake
}

/// The engine's state events that play on the PC: each one's current track and position.
/// One local play: the current track and the position.
type LocalPlay = (Option<TrackRef>, u64);

#[derive(Clone, Default)]
struct LocalPlays(Arc<Mutex<Vec<LocalPlay>>>);

impl LocalPlays {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

fn local_plays(engine: &Engine) -> LocalPlays {
    let plays = LocalPlays::default();
    let seen = plays.clone();
    engine.subscribe(Arc::new(move |event| {
        if let oxitide_audio::engine::EngineEvent::State(state) = event {
            if state.playing && state.cast.is_none() {
                seen.0.lock().unwrap().push((
                    state.current.as_ref().map(|i| i.track_id.clone()),
                    state.position_ms,
                ));
            }
        }
    }));
    plays
}

impl Rig {
    /// A cast at the queue's second item; `playing` has the device play it (its `play`
    /// answers PLAYING at 1 s).
    async fn cast_second_item(&self, playing: bool) {
        self.engine
            .handle(EngineCmd::RestoreSession {
                items: tidal(&[1, 2, 3]),
                start: 1,
                position_ms: 0,
                shuffle: false,
                repeat: RepeatMode::Off,
            })
            .unwrap();
        self.controller
            .cast_to(self.ctx(), DEVICE.into(), None, StartedBy::Desktop)
            .await
            .expect("the cast starts");
        if playing {
            self.engine.handle(EngineCmd::PlayPause).unwrap();
            let engine = self.engine.clone();
            eventually("the device plays", || {
                let state = engine.state();
                state.playing && state.position_ms >= 1_000
            })
            .await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_devices_stops_the_first_and_plays_on_the_second_where_it_was() {
    let rig = rig().await;
    let kitchen = second_device(&rig).await;
    rig.cast_second_item(true).await;
    let first_queue = rig.store.read().unwrap().queue_id.unwrap();
    let plays = local_plays(&rig.engine);

    rig.controller
        .cast_to(rig.ctx(), DEVICE_2.into(), None, StartedBy::Desktop)
        .await
        .expect("the switch");

    // The second device loads the first's item, past its position, playing.
    assert_eq!(kitchen.count("loadCloudQueue"), 1);
    let load = kitchen.last("loadCloudQueue").unwrap();
    assert_eq!(load["currentMediaInfo"]["mediaId"], "2", "{load}");
    assert_eq!(load["autoplay"], true, "{load}");
    let position = load["position"].as_u64().unwrap();
    assert!((1_000..20_000).contains(&position), "{position}");
    let state = rig.engine.state();
    assert_eq!(state.cast.as_ref().unwrap().device_id, DEVICE_2);
    assert_eq!(state.current_index, Some(1));
    let status = rig.controller.status();
    assert_eq!(status.phase, CastPhaseDto::Casting);
    assert_eq!(status.device.unwrap().name, NAME_2);
    assert_eq!(plays.count(), 0, "nothing played on the PC");
    assert!(rig.ui.notices().is_empty(), "a switch asked for");

    // The first is stopped as *Stop* stops it: `endSession` and its queue's `DELETE`.
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
    let cloud = &rig.cloud;
    eventually("the DELETE", || cloud.deletes().contains(&first_queue)).await;
    // cast.json is the second's; the first's finish neither removes it nor leaves its
    // deleted queue listed.
    let store = &rig.store;
    eventually("the first cast's finish", || {
        store
            .read()
            .is_some_and(|r| r.device_id == DEVICE_2 && r.queues_to_delete.is_empty())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let record = rig.store.read().expect("the second cast's record");
    assert_eq!(record.device_id, DEVICE_2);
    assert_ne!(record.queue_id.as_ref(), Some(&first_queue));
    let events = rig.events();
    assert!(events.contains(&CastEvent::stopped(StopReason::Switched)));
    assert!(events.contains(&CastEvent::CastStarted {
        by: StartedBy::Desktop,
        device: NAME_2.into()
    }));
    assert_eq!(rig.known.list().len(), 2);

    rig.controller.stop(false, StopReason::User);
    eventually("the second's endSession", || {
        kitchen.count("endSession") == 1
    })
    .await;
}

/// The phone's *Play on* switches too; a paused device's switch loads paused, and a
/// first `DELETE` that fails stays listed beside the second cast's record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_phone_switches_a_paused_cast_and_an_undeleted_queue_stays_listed() {
    let rig = rig().await;
    let kitchen = second_device(&rig).await;
    rig.cast_second_item(false).await;
    let first_queue = rig.store.read().unwrap().queue_id.unwrap();
    rig.cloud
        .0
        .lock()
        .unwrap()
        .failing
        .push(first_queue.clone());
    rig.known
        .record_at(DEVICE_2, NAME_2, 1_700_000_000)
        .unwrap();
    let plays = local_plays(&rig.engine);

    rig.controller
        .remote_cast_to(rig.ctx(), DEVICE_2.into())
        .await
        .expect("the phone's switch");
    let load = kitchen.last("loadCloudQueue").unwrap();
    assert_eq!(load["autoplay"], false, "{load}");
    assert_eq!(load["currentMediaInfo"]["mediaId"], "2", "{load}");
    assert!(!rig.engine.state().playing);
    assert_eq!(plays.count(), 0);

    let store = &rig.store;
    eventually("the first's queue listed", || {
        store.read().is_some_and(|r| {
            r.device_id == DEVICE_2 && r.queues_to_delete.iter().any(|q| q.id == first_queue)
        })
    })
    .await;
    assert!(rig.events().contains(&CastEvent::CastStarted {
        by: StartedBy::Phone,
        device: NAME_2.into()
    }));
    rig.controller.stop(false, StopReason::Phone);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_is_refused_while_a_cast_connects() {
    let rig = rig().await;
    let _kitchen = second_device(&rig).await;
    rig.queue(tidal(&[1, 2]));
    *rig.finder.delay.lock().unwrap() = Some(Duration::from_millis(400));
    let first = rig
        .controller
        .cast_to(rig.ctx(), DEVICE.into(), None, StartedBy::Desktop);
    let second = async {
        let ui = &rig.ui;
        eventually("connecting", || {
            ui.statuses
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.phase == CastPhaseDto::Connecting)
        })
        .await;
        rig.controller
            .cast_to(rig.ctx(), DEVICE_2.into(), None, StartedBy::Desktop)
            .await
    };
    let (first, second) = tokio::join!(first, second);
    first.expect("the first cast starts");
    assert_eq!(code(second), "already_casting");
    assert_eq!(
        rig.engine.state().cast.as_ref().unwrap().device_id,
        DEVICE,
        "the first goes on"
    );
    rig.controller.stop(false, StopReason::User);
}

/// A second cast that fails leaves the PC holding the queue, paused at the handback.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_switch_leaves_the_pc_paused_where_the_first_device_was() {
    let rig = rig().await;
    rig.cast_second_item(true).await;
    let plays = local_plays(&rig.engine);
    let result = rig
        .controller
        .cast_to(
            rig.ctx(),
            "fake-device-0003".into(),
            None,
            StartedBy::Desktop,
        )
        .await;
    assert_eq!(code(result), "not_found");
    let state = rig.engine.state();
    assert!(state.cast.is_none(), "handed back");
    assert!(!state.playing, "paused");
    assert_eq!(state.current_index, Some(1));
    assert!(state.position_ms >= 1_000, "{}", state.position_ms);
    assert_eq!(plays.count(), 0);
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
    assert!(rig.ui.notices().is_empty(), "the failure is the call's");
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
}

/// A PC output picked while casting: the cast stops, the output applies, and the PC plays
/// on only if the device was playing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pc_output_picked_while_casting_moves_playback_to_the_pc() {
    // Paused on the device: paused on the PC.
    let rig = rig().await;
    rig.cast_second_item(false).await;
    let plays = local_plays(&rig.engine);
    let applied = AtomicUsize::new(0);
    rig.controller.to_pc(&rig.engine, || {
        assert!(rig.engine.state().cast.is_none(), "after the stop");
        applied.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(applied.load(Ordering::SeqCst), 1);
    assert!(!rig.engine.state().playing);
    assert_eq!(plays.count(), 0);
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
    assert!(rig.events().contains(&CastEvent::stopped(StopReason::ToPc)));
    // Not casting: only the output.
    rig.controller.to_pc(&rig.engine, || {
        applied.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(applied.load(Ordering::SeqCst), 2);
    assert_eq!(plays.count(), 0);

    // Playing on the device: plays on on the PC, from the handed-back item. The rig's
    // tracks are unavailable, so the PC skips past it at once: the handed-back point is
    // read between the stop and the play (`apply`), and what the PC played is what it
    // asked its source for. Not necessarily first: the next item's prefetch starts with
    // it and may ask sooner.
    let rig = self::rig().await;
    rig.cast_second_item(true).await;
    let asked_before = rig.silent.resolved().len();
    let handed_back = Mutex::new(None);
    rig.controller.to_pc(&rig.engine, || {
        let state = rig.engine.state();
        *handed_back.lock().unwrap() =
            Some((state.current.map(|item| item.track_id), state.position_ms));
    });
    assert!(rig.engine.state().cast.is_none());
    let (track, position) = handed_back.lock().unwrap().take().expect("applied");
    assert_eq!(track, Some(TrackRef::tidal(2)), "the handed-back item");
    assert!(position >= 1_000, "{position}");
    let silent = &rig.silent;
    eventually("the PC plays the handed-back item", || {
        silent.resolved()[asked_before..].contains(&TrackRef::tidal(2))
    })
    .await;
    assert!(rig.events().contains(&CastEvent::stopped(StopReason::ToPc)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_responding_is_a_notice_only_while_casting() {
    let rig = rig().await;
    rig.controller.engine_error("cast_not_responding");
    assert!(rig.ui.notices().is_empty());
    rig.cast().await;
    rig.controller.engine_error("cast_lost");
    rig.controller.engine_error("cast_not_responding");
    assert_eq!(rig.ui.notices(), ["not_responding"]);
    assert_eq!(
        rig.ui.last().phase,
        CastPhaseDto::Casting,
        "the cast goes on"
    );
    rig.controller.stop(false, StopReason::User);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quality_change_while_casting_reaches_the_device() {
    let rig = rig().await;
    rig.controller.set_quality(Quality::Max); // not casting: nothing
    rig.cast().await;
    rig.controller.set_quality(Quality::Max);
    let fake = &rig.fake;
    eventually("updateServerInfo", || fake.count("updateServerInfo") == 1).await;
    rig.controller.stop(false, StopReason::User);
}

/// Spec §5.4: the slider sets the device's volume while casting; it never becomes the PC's
/// saved volume, and the PC's own comes back on the handback.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_device_s_volume_is_never_saved_as_the_pc_s() {
    let rig = rig().await;
    rig.engine.handle(EngineCmd::SetVolume(0.8)).unwrap();
    assert!(crate::commands::saves_volume(&rig.engine.state()));
    rig.cast().await;
    rig.engine.handle(EngineCmd::SetVolume(0.2)).unwrap();
    let fake = &rig.fake;
    eventually("setVolume", || fake.count("setVolume") >= 1).await;
    assert!(
        !crate::commands::saves_volume(&rig.engine.state()),
        "the device's level is not the PC's"
    );
    rig.controller.stop(false, StopReason::User);
    let state = rig.engine.state();
    assert!((state.volume - 0.8).abs() < 1e-6, "{}", state.volume);
    assert!(crate::commands::saves_volume(&state));
}

// ---- quit and exit (TC-D3, TC-D10) ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_quit_follows_the_setting_only_while_casting() {
    let rig = rig().await;
    for on_quit in [
        ConnectOnQuit::Ask,
        ConnectOnQuit::Stop,
        ConnectOnQuit::Leave,
    ] {
        assert_eq!(rig.controller.quit_step(on_quit), QuitStep::Exit);
    }
    assert_eq!(
        rig.controller.quit_answer(QuitChoice::Stop),
        Some(QuitStep::Exit)
    );
    rig.cast().await;
    assert_eq!(
        rig.controller.quit_step(ConnectOnQuit::Ask),
        QuitStep::Ask(NAME.into())
    );
    assert_eq!(
        rig.controller.quit_step(ConnectOnQuit::Stop),
        QuitStep::Stop
    );
    assert_eq!(
        rig.controller.quit_step(ConnectOnQuit::Leave),
        QuitStep::Leave
    );
    assert_eq!(rig.controller.quit_answer(QuitChoice::Cancel), None);
    assert_eq!(
        rig.controller.quit_answer(QuitChoice::Leave),
        Some(QuitStep::Leave)
    );
    assert_eq!(
        rig.controller.quit_answer(QuitChoice::Stop),
        Some(QuitStep::Stop)
    );
    rig.controller.stop(false, StopReason::User);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leave_it_playing_keeps_cast_json_and_sends_no_end() {
    let rig = rig().await;
    rig.cast().await;
    let before = rig.store.read().unwrap();
    rig.controller.stop(true, StopReason::LeftPlaying);
    assert!(rig.engine.state().cast.is_none());
    let kept = rig.store.read().expect("kept for the next start");
    assert_eq!(kept.queue_id, before.queue_id);
    assert!(kept.written_at >= now_unix() - 5);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.fake.count("endSession"), 0);
    assert!(rig.cloud.deletes().is_empty());
    assert!(rig.store.exists(), "the watcher keeps it too");
    assert!(rig
        .events()
        .contains(&CastEvent::stopped(StopReason::LeftPlaying)));
}

/// TC-D10: the exit's stop within its 300 ms against a device and a queue API that never
/// answer; the queue it could not delete is listed for the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_now_keeps_its_budget_against_a_stalled_device() {
    let rig = rig().await;
    rig.cast().await;
    let queue = rig.store.read().unwrap().queue_id.unwrap();
    rig.fake.set_silent("endSession");
    rig.cloud.0.lock().unwrap().delete_delay = Some(Duration::from_secs(5));
    let controller = &rig.controller;
    let took = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let started = Instant::now();
                assert!(controller.end_now(EXIT_BUDGET, StopReason::Exit));
                started.elapsed()
            })
            .join()
            .unwrap()
    });
    assert!(took < Duration::from_millis(500), "took {took:?}");
    assert_eq!(rig.fake.count("endSession"), 1, "sent within the budget");
    let left = rig.store.read().expect("cast.json lists what is left");
    assert!(left.queue_id.is_none(), "nothing to reattach");
    assert_eq!(
        left.queues_to_delete
            .iter()
            .map(|q| q.id.as_str())
            .collect::<Vec<_>>(),
        [queue.as_str()]
    );
    assert!(
        !rig.controller.end_now(EXIT_BUDGET, StopReason::Exit),
        "once"
    );
    assert!(rig.events().contains(&CastEvent::stopped(StopReason::Exit)));
}

// ---- startup and reattach (TC-D11) ----

fn left_record(queue: &str) -> CastRecord {
    CastRecord {
        device_id: DEVICE.into(),
        device_name: NAME.into(),
        session_id: oxitide_connect::testing::FAKE_SESSION.into(),
        queue_id: Some(queue.into()),
        etag: None,
        queue_rev: 1,
        queues_to_delete: Vec::new(),
        written_at: 0,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_does_nothing_without_cast_json() {
    let rig = rig().await;
    let asked = AtomicUsize::new(0);
    rig.controller
        .startup(
            async {
                asked.fetch_add(1, Ordering::SeqCst);
                Some(rig.client.clone())
            },
            true,
        )
        .await;
    assert_eq!(asked.load(Ordering::SeqCst), 0, "not even the client");
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0, "no browse");
    assert!(rig.ui.offers.lock().unwrap().is_empty());
    assert!(rig.events().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_deletes_the_leftovers_and_a_gone_device_s_queue() {
    let rig = rig().await;
    rig.cloud.add("left-1", &[5]);
    rig.cloud.add("left-2", &[6]);
    rig.cloud.add("played", &[1, 2]);
    let mut record = left_record("played");
    record.queues_to_delete = vec![
        QueueToDelete {
            id: "left-1".into(),
            etag: Some(etag(1)),
        },
        QueueToDelete {
            id: "left-2".into(),
            etag: None,
        },
    ];
    rig.store.write(&record).unwrap();
    rig.finder.devices.lock().unwrap().clear();
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 1);
    assert!(rig.cloud.queue_ids().is_empty(), "every queue deleted");
    assert!(!rig.store.exists(), "the file goes");
    assert!(rig.ui.offers.lock().unwrap().is_empty());
    assert!(matches!(
        rig.events().as_slice(),
        [CastEvent::Reattach {
            found: ReattachFound::Gone,
            ..
        }]
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_keeps_the_file_while_signed_out_and_lists_a_leftover_it_could_not_delete() {
    let rig = rig().await;
    rig.store.write(&left_record("played")).unwrap();
    rig.controller.startup(async { None }, true).await;
    assert!(rig.store.exists());
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0);

    // A leftovers-only file whose queue answers with an error stays listed.
    let rig = self::rig().await;
    rig.cloud.add("failing", &[1]);
    rig.cloud.0.lock().unwrap().failing.push("failing".into());
    let record = CastRecord {
        device_id: String::new(),
        queue_id: None,
        queues_to_delete: vec![QueueToDelete {
            id: "failing".into(),
            etag: Some(etag(1)),
        }],
        ..left_record("x")
    };
    rig.store.write(&record).unwrap();
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    assert_eq!(rig.finder.browses.load(Ordering::SeqCst), 0, "no device");
    assert_eq!(rig.store.read().unwrap().queues_to_delete.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_found_device_is_offered_and_reconnect_rejoins_without_a_new_queue() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2, 3]);
    rig.store
        .write_at(&left_record("played"), now_unix() - 60)
        .unwrap();
    rig.fake.state.joined_first.store(true, Ordering::SeqCst);
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    assert_eq!(*rig.ui.offers.lock().unwrap(), [NAME.to_string()]);
    assert_eq!(
        rig.controller.status().reattach_offer.as_deref(),
        Some(NAME)
    );

    rig.queue(tidal(&[1, 2, 3]));
    rig.controller
        .reattach(rig.ctx(), true)
        .await
        .expect("rejoined");
    assert!(rig.engine.state().cast.is_some());
    assert_eq!(rig.controller.status().reattach_offer, None, "answered");
    assert_eq!(
        rig.fake.count("loadCloudQueue"),
        0,
        "the device keeps its queue"
    );
    assert_eq!(
        rig.cloud.queue_ids(),
        ["played".to_string()],
        "no new queue"
    );
    let found = rig.events().into_iter().find_map(|e| match e {
        CastEvent::Reattach {
            found,
            since_quit_s,
            ..
        } => Some((found, since_quit_s)),
        _ => None,
    });
    let (found, since) = found.expect("the reattach's finding is logged");
    assert_ne!(found, ReattachFound::Gone);
    assert!((55..120).contains(&since), "{since}");
    assert_eq!(
        rig.store.read().unwrap().queue_id.as_deref(),
        Some("played")
    );
    rig.controller.stop(false, StopReason::User);
    let cloud = &rig.cloud;
    eventually("the DELETE", || cloud.queue_ids().is_empty()).await;
}

/// The bench, 2026-12-01: after a reattach the device's reports must move the engine (the
/// player bar) as they do after a fresh cast: playing, the device's progress, a pause.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reattached_cast_follows_the_device_s_reports() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2, 3]);
    rig.store.write(&left_record("played")).unwrap();
    rig.fake.state.joined_first.store(true, Ordering::SeqCst);
    rig.fake.state.on_start.lock().unwrap().extend([
        json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": "played-item-0", "mediaId": "1"}}),
        json!({"command": "notifyPlayerStatusChanged", "playerState": "PAUSED", "progress": 0}),
    ]);
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    rig.queue(tidal(&[1, 2, 3]));
    rig.controller
        .reattach(rig.ctx(), true)
        .await
        .expect("rejoined");
    assert!(rig.engine.state().cast.is_some());
    let positions = Arc::new(Mutex::new(Vec::new()));
    let seen = positions.clone();
    rig.engine.subscribe(Arc::new(move |event| {
        if let oxitide_audio::engine::EngineEvent::Position { position_ms, .. } = event {
            seen.lock().unwrap().push(position_ms);
        }
    }));

    // Played at the device (or by a Play from here): the engine follows.
    rig.fake.send(
        json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING", "progress": 61_000})
            .to_string(),
    );
    let engine = rig.engine.clone();
    eventually("the engine plays at the device's progress", || {
        let state = engine.state();
        state.playing && state.position_ms >= 61_000
    })
    .await;
    eventually("a position event", || {
        positions.lock().unwrap().iter().any(|p| *p >= 61_000)
    })
    .await;
    rig.fake.send(
        json!({"command": "notifyPlayerStatusChanged", "playerState": "PAUSED", "progress": 64_000})
            .to_string(),
    );
    eventually("the engine pauses with the device", || {
        let state = engine.state();
        !state.playing && state.position_ms == 64_000
    })
    .await;

    // A stop after a reattach hands back cleanly, paused where the device was.
    rig.controller.stop(false, StopReason::User);
    let state = rig.engine.state();
    assert!(state.cast.is_none());
    assert!(!state.playing);
    assert_eq!(state.position_ms, 64_000);
    let cloud = &rig.cloud;
    eventually("the DELETE", || cloud.queue_ids().is_empty()).await;
    eventually("cast.json removed", || !rig.store.exists()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_it_ends_the_left_session_and_deletes_its_queue() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2]);
    rig.store.write(&left_record("played")).unwrap();
    rig.fake.state.joined_first.store(true, Ordering::SeqCst);
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    rig.controller
        .reattach(rig.ctx(), false)
        .await
        .expect("stopped");
    assert_eq!(rig.fake.count("endSession"), 1);
    assert!(rig.cloud.queue_ids().is_empty());
    assert!(!rig.store.exists());
    assert!(rig.engine.state().cast.is_none(), "nothing cast");
    assert_eq!(rig.controller.status().reattach_offer, None);
    // Answered once.
    rig.controller.reattach(rig.ctx(), false).await.unwrap();
    assert_eq!(rig.fake.count("endSession"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_started_a_new_session_reads_as_stopped() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2]);
    rig.store.write(&left_record("played")).unwrap();
    // `joined: false`: the old session and its playback are over.
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    rig.queue(tidal(&[1, 2]));
    let result = rig.controller.reattach(rig.ctx(), true).await;
    assert_eq!(code(result), "failed");
    assert!(rig.engine.state().cast.is_none());
    assert!(rig.cloud.queue_ids().is_empty(), "its queue goes");
    assert!(!rig.store.exists());
    assert!(rig.events().iter().any(|e| matches!(
        e,
        CastEvent::Reattach {
            found: ReattachFound::Stopped,
            ..
        }
    )));
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
}

/// A failed *Reconnect* (the device answered the browse, the rejoin did not get through)
/// keeps the offer and the device's queue, for another try.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_reconnect_keeps_the_offer_and_the_device_s_queue() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2, 3]);
    rig.store.write(&left_record("played")).unwrap();
    rig.fake.state.joined_first.store(true, Ordering::SeqCst);
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    rig.queue(tidal(&[1, 2, 3]));
    rig.fake.state.refuse.store(true, Ordering::SeqCst);
    let result = rig.controller.reattach(rig.ctx(), true).await;
    assert!(result.is_err(), "{result:?}");
    assert!(rig.engine.state().cast.is_none());
    assert_eq!(
        rig.controller.status().reattach_offer.as_deref(),
        Some(NAME),
        "kept"
    );
    assert_eq!(rig.cloud.queue_ids(), ["played".to_string()], "not deleted");
    assert_eq!(
        rig.store.read().unwrap().queue_id.as_deref(),
        Some("played")
    );
    // The device answers again: the same offer rejoins.
    rig.fake.state.refuse.store(false, Ordering::SeqCst);
    rig.controller
        .reattach(rig.ctx(), true)
        .await
        .expect("rejoined");
    assert!(rig.engine.state().cast.is_some());
    rig.controller.stop(false, StopReason::User);
}

/// A cast to the device that started while the startup waited for TIDAL answers the
/// offer: none is raised, the cast goes on, and the old queue is deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cast_started_during_the_startup_wait_answers_the_offer() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2]);
    rig.store.write(&left_record("played")).unwrap();
    rig.controller
        .startup(
            async {
                rig.cast().await;
                Some(rig.client.clone())
            },
            true,
        )
        .await;
    assert!(rig.ui.offers.lock().unwrap().is_empty(), "no offer");
    assert_eq!(rig.controller.status().reattach_offer, None);
    assert_eq!(
        rig.finder.browses.load(Ordering::SeqCst),
        1,
        "the cast's only"
    );
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Casting);
    assert!(rig.engine.state().cast.is_some(), "the cast goes on");
    assert!(
        !rig.cloud.queue_ids().contains(&"played".to_string()),
        "the old queue is deleted"
    );
    let file = rig.store.read().unwrap();
    assert!(file.queue_id.is_some_and(|q| q != "played"));
    assert!(file.queues_to_delete.is_empty());
    rig.controller.stop(false, StopReason::User);
}

/// An offer raised, then a cast to its device from the output menu: the offer goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cast_to_the_offered_device_drops_the_offer() {
    let rig = rig().await;
    rig.cloud.add("played", &[1, 2]);
    rig.store.write(&left_record("played")).unwrap();
    rig.controller
        .startup(async { Some(rig.client.clone()) }, true)
        .await;
    assert_eq!(*rig.ui.offers.lock().unwrap(), [NAME.to_string()]);
    rig.cast().await;
    assert_eq!(rig.controller.status().reattach_offer, None);
    let last = rig.ui.last();
    assert_eq!(last.phase, CastPhaseDto::Casting);
    assert_eq!(last.reattach_offer, None, "the window hears it");
    rig.controller.stop(false, StopReason::User);
}

/// A stop while the device loads the queue: `cast_to` answers at once, and the cast leaves
/// no record, no known device and no start in the log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_while_the_device_loads_answers_cast_to_and_leaves_nothing() {
    let rig = rig().await;
    // No answer and no notice: a device that shows the new queue has taken
    // the load even without a result (T67a).
    rig.fake.ignore("loadCloudQueue");
    rig.queue(tidal(&[1, 2, 3]));
    let stopped_at = Mutex::new(None::<Instant>);
    let cast = rig
        .controller
        .cast_to(rig.ctx(), DEVICE.into(), None, StartedBy::Desktop);
    let stop = async {
        let fake = &rig.fake;
        eventually("loadCloudQueue", || fake.count("loadCloudQueue") >= 1).await;
        *stopped_at.lock().unwrap() = Some(Instant::now());
        rig.controller.stop(false, StopReason::User);
    };
    let (result, ()) = tokio::join!(cast, stop);
    let took = stopped_at.lock().unwrap().unwrap().elapsed();
    result.expect("a stop is no failure");
    assert!(
        took < Duration::from_secs(2),
        "answered {took:?} after the stop"
    );
    assert!(rig.engine.state().cast.is_none());
    assert_eq!(rig.controller.status().phase, CastPhaseDto::Idle);
    assert!(rig.known.list().is_empty(), "never reached the device");
    let store = &rig.store;
    eventually("no cast.json", || !store.exists()).await;
    assert!(!rig
        .events()
        .iter()
        .any(|e| matches!(e, CastEvent::CastStarted { .. })));
}
