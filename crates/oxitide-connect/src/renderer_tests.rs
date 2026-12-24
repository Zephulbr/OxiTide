//! The adapter against T56's fake receiver (`127.0.0.1`, a test CA through
//! `SessionOptions::test_trust`) and a fake cloud queue on wiremock. Never
//! live TIDAL, never a multicast socket: the browse after a lost socket is
//! a `Locator` the test supplies. Reports go to a plain channel the tests
//! read (`Reports::Test`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use oxitide_audio::queue::{QueueItem, RepeatMode as EngineRepeat};
use oxitide_audio::render::{RenderItem, RenderQueue, RenderReport, Renderer};
use oxitide_core::{Quality, TrackRef};
use oxitide_tidal::auth::SessionInfo;
use oxitide_tidal::token_store::{MemoryStore, TokenSet};
use oxitide_tidal::TidalClient;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::controller::{unix_now, Reports};
use crate::renderer::{connect_to, reattach_to};
use crate::testing::{
    fixture, Certs, FakeReceiver, LogCapture, QueueModel, FAKE_SESSION, FAKE_TOKEN, FAKE_TOKEN_2,
    FAKE_USER,
};
use crate::tls::Trust;
use crate::{
    CastNote, CastOptions, CastPhase, ConnectRenderer, DeviceId, EndReason, Locator, PlayerState,
    Reattached, SavedCast, SessionOptions, Target, Timing,
};

const NAME: &str = "Fake Living Room";
const TXT_ID: &str = "fake-device-0001";

// ---- a fake cloud queue (wiremock) ----

struct CloudQueue {
    /// (item id, media id)
    items: Vec<(String, String)>,
    etag: u64,
}

#[derive(Default)]
struct CloudState {
    queues: HashMap<String, CloudQueue>,
    next: u64,
    /// One entry per request: "POST", "GET", "GET items", "PUT", "PATCH",
    /// "DELETE item", "DELETE".
    log: Vec<String>,
    stale_next_write: bool,
    fail_create: Option<u16>,
    unlisted_puts: bool,
    delete_delay: Option<Duration>,
}

#[derive(Clone, Default)]
struct Cloud(Arc<Mutex<CloudState>>);

fn queue_id(n: u64) -> String {
    format!("00000000-0000-4000-8000-0000000c{n:04}")
}

fn item_id(n: u64) -> String {
    format!("00000000-0000-4000-8000-0000000b{n:04}")
}

fn item_json(id: &str, media: &str) -> Value {
    json!({"id": id, "media_id": media, "type": "track", "properties": {"active": "false"}})
}

impl Cloud {
    fn count(&self, what: &str) -> usize {
        self.0
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|l| *l == what)
            .count()
    }

    fn queue_count(&self) -> usize {
        self.0.lock().unwrap().queues.len()
    }

    /// The media ids of the one queue there is.
    fn media(&self) -> Vec<u64> {
        let state = self.0.lock().unwrap();
        let mut queues = state.queues.values();
        match (queues.next(), queues.next()) {
            (Some(q), None) => q.items.iter().map(|(_, m)| m.parse().unwrap()).collect(),
            _ => Vec::new(),
        }
    }

    fn items(&self) -> Vec<(String, String)> {
        let state = self.0.lock().unwrap();
        state
            .queues
            .values()
            .next()
            .map(|q| q.items.clone())
            .unwrap_or_default()
    }

    fn set(&self, f: impl FnOnce(&mut CloudState)) {
        f(&mut self.0.lock().unwrap());
    }
}

fn etag_header(n: u64) -> String {
    format!("\"e{n}\"")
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
        let if_match = req
            .headers
            .get("if-match")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        let gone = || {
            ResponseTemplate::new(404).set_body_json(
                json!({"status": 404, "subStatus": 0, "userMessage": "queue_not_found"}),
            )
        };
        let method = req.method.as_str().to_string();
        let write = matches!(method.as_str(), "PUT" | "PATCH" | "DELETE");
        if write && std::mem::take(&mut s.stale_next_write) {
            s.log.push(format!("{method} stale"));
            return ResponseTemplate::new(412);
        }
        match (method.as_str(), parts.as_slice()) {
            ("POST", ["queues"]) => {
                s.log.push("POST".into());
                if let Some(code) = s.fail_create {
                    return ResponseTemplate::new(code);
                }
                s.next += 1;
                let id = queue_id(s.next);
                let mut items = Vec::new();
                for item in body["items"].as_array().cloned().unwrap_or_default() {
                    s.next += 1;
                    items.push((
                        item_id(s.next),
                        item["media_id"].as_str().unwrap().to_string(),
                    ));
                }
                let listed: Vec<Value> = items.iter().map(|(i, m)| item_json(i, m)).collect();
                s.queues.insert(id.clone(), CloudQueue { items, etag: 1 });
                ResponseTemplate::new(201)
                    .insert_header("etag", etag_header(1).as_str())
                    .set_body_json(
                        json!({"id": id, "items": listed, "properties": body["properties"],
                        "repeat_mode": body["repeat_mode"], "shuffled": false}),
                    )
            }
            ("GET", ["queues", id]) => {
                s.log.push("GET".into());
                let Some(q) = s.queues.get(*id) else {
                    return gone();
                };
                let listed: Vec<Value> = q
                    .items
                    .iter()
                    .take(100)
                    .map(|(i, m)| item_json(i, m))
                    .collect();
                ResponseTemplate::new(200)
                    .insert_header("etag", etag_header(q.etag).as_str())
                    .set_body_json(
                        json!({"id": id, "items": listed, "repeat_mode": "off", "shuffled": false}),
                    )
            }
            ("GET", ["queues", id, "items"]) => {
                s.log.push("GET items".into());
                let Some(q) = s.queues.get(*id) else {
                    return gone();
                };
                let pairs: HashMap<String, String> = req.url.query_pairs().into_owned().collect();
                let offset: usize = pairs
                    .get("offset")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let limit: usize = pairs
                    .get("limit")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(100);
                let page: Vec<Value> = q
                    .items
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|(i, m)| item_json(i, m))
                    .collect();
                ResponseTemplate::new(200)
                    .insert_header("etag", etag_header(q.etag).as_str())
                    .set_body_json(json!({"items": page, "total": q.items.len()}))
            }
            ("PUT", ["queues", id, "items"]) => {
                s.log.push("PUT".into());
                let unlisted = s.unlisted_puts;
                let mut next = s.next;
                let Some(q) = s.queues.get_mut(*id) else {
                    return gone();
                };
                if if_match.as_deref() != Some(etag_header(q.etag).as_str()) {
                    return ResponseTemplate::new(412);
                }
                let mut new = Vec::new();
                for item in body["items"].as_array().cloned().unwrap_or_default() {
                    next += 1;
                    new.push((
                        item_id(next),
                        item["media_id"].as_str().unwrap().to_string(),
                    ));
                }
                let anchor = body["item_id"]
                    .as_str()
                    .and_then(|a| q.items.iter().position(|(i, _)| i == a));
                let at = match (body["mode"].as_str(), anchor) {
                    (Some("prepend"), Some(p)) => p,
                    (Some("prepend"), None) => 0,
                    (_, Some(p)) => p + 1,
                    (_, None) => q.items.len(),
                };
                q.items.splice(at..at, new.clone());
                q.etag += 1;
                let etag = q.etag;
                s.next = next;
                let response =
                    ResponseTemplate::new(200).insert_header("etag", etag_header(etag).as_str());
                if unlisted {
                    response
                } else {
                    let listed: Vec<Value> = new.iter().map(|(i, m)| item_json(i, m)).collect();
                    response.set_body_json(json!({"items": listed}))
                }
            }
            ("PATCH", ["queues", id, "items"]) => {
                s.log.push("PATCH".into());
                let Some(q) = s.queues.get_mut(*id) else {
                    return gone();
                };
                if if_match.as_deref() != Some(etag_header(q.etag).as_str()) {
                    return ResponseTemplate::new(412);
                }
                let ids: Vec<String> = body["ids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                let moved: Vec<(String, String)> = ids
                    .iter()
                    .filter_map(|id| q.items.iter().find(|(i, _)| i == id).cloned())
                    .collect();
                q.items.retain(|(i, _)| !ids.contains(i));
                let at = match body["after"].as_str() {
                    None => 0,
                    Some(after) => q.items.iter().position(|(i, _)| i == after).unwrap() + 1,
                };
                q.items.splice(at..at, moved);
                q.etag += 1;
                ResponseTemplate::new(204).insert_header("etag", etag_header(q.etag).as_str())
            }
            ("DELETE", ["queues", id, "items", uid]) => {
                s.log.push("DELETE item".into());
                let Some(q) = s.queues.get_mut(*id) else {
                    return gone();
                };
                if if_match.as_deref() != Some(etag_header(q.etag).as_str()) {
                    return ResponseTemplate::new(412);
                }
                q.items.retain(|(i, _)| i != uid);
                q.etag += 1;
                ResponseTemplate::new(204).insert_header("etag", etag_header(q.etag).as_str())
            }
            ("DELETE", ["queues", id]) => {
                s.log.push("DELETE".into());
                let delay = s.delete_delay;
                let Some(q) = s.queues.get(*id) else {
                    return gone();
                };
                if if_match.as_deref() != Some(etag_header(q.etag).as_str()) {
                    return ResponseTemplate::new(412);
                }
                if delay.is_none() {
                    s.queues.remove(*id);
                }
                let response = ResponseTemplate::new(204);
                match delay {
                    Some(delay) => response.set_delay(delay),
                    None => response,
                }
            }
            _ => ResponseTemplate::new(400),
        }
    }
}

// ---- the rig ----

struct Rig {
    certs: Certs,
    fake: FakeReceiver,
    server: MockServer,
    cloud: Cloud,
    client: TidalClient,
    reports: std_mpsc::Receiver<RenderReport>,
    tx: std_mpsc::Sender<RenderReport>,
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
        session: SessionOptions {
            timing: timing(),
            test_trust: Some(Trust::from_ca_der(&certs.ca)),
        },
        play_fallback: Duration::from_millis(300),
        coalesce: Duration::from_millis(30),
        coalesce_max: Duration::from_millis(300),
        not_responding_every: Duration::from_secs(60),
        refresh_margin: Duration::from_secs(300),
        no_expiry_refresh: Duration::from_secs(1800),
        min_refresh_gap: Duration::ZERO,
        relocate_for: Duration::from_millis(100),
        status_wait: Duration::from_millis(300),
        server_error_window: Duration::from_secs(10),
        select_wait: Duration::from_secs(2),
        retire_after: Duration::from_millis(10),
        locator: Locator::new(|_, _| Box::pin(async { None })),
    }
}

fn client_for(server: &MockServer, expires_at: Option<i64>) -> TidalClient {
    TidalClient::new(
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
            expires_at,
        },
        Arc::new(MemoryStore::default()),
    )
}

async fn rig_with(expires_at: Option<i64>) -> Rig {
    let certs = Certs::generate();
    let fake = FakeReceiver::start(&certs.leaf, &certs.leaf_key).await;
    let server = MockServer::start().await;
    let cloud = Cloud::default();
    Mock::given(path_regex("^/connectqueue/v1/.*"))
        .respond_with(cloud.clone())
        .mount(&server)
        .await;
    let client = client_for(&server, expires_at);
    let (tx, reports) = std_mpsc::channel();
    Rig {
        certs,
        fake,
        server,
        cloud,
        client,
        reports,
        tx,
    }
}

async fn rig() -> Rig {
    rig_with(Some(unix_now() + 3_600)).await
}

/// A token endpoint answering `FAKE_TOKEN_2`; counts its calls.
async fn mount_token(server: &MockServer, expires_in: Option<u64>) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(move |_: &Request| {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut body = json!({"access_token": FAKE_TOKEN_2, "refresh_token": "rt2", "token_type": "Bearer"});
            if let Some(secs) = expires_in {
                body["expires_in"] = json!(secs);
            }
            ResponseTemplate::new(200).set_body_json(body)
        })
        .mount(server)
        .await;
    calls
}

fn target_at(fake: &FakeReceiver) -> Target {
    Target {
        name: NAME.into(),
        id: Some(DeviceId::new(TXT_ID)),
        addr: fake.addr,
    }
}

fn track(id: u64) -> QueueItem {
    QueueItem {
        track_id: TrackRef::tidal(id),
        title: format!("Song {id}"),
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

fn local(name: &str) -> QueueItem {
    QueueItem {
        track_id: TrackRef::new("local", name).unwrap(),
        ..track(1)
    }
}

fn rq(items: &[QueueItem], rev: u64, current: Option<usize>) -> RenderQueue {
    RenderQueue {
        items: Arc::new(items.to_vec()),
        rev,
        current,
    }
}

fn tracks(ids: impl IntoIterator<Item = u64>) -> Vec<QueueItem> {
    ids.into_iter().map(track).collect()
}

fn castable_media(items: &[QueueItem]) -> Vec<u64> {
    items.iter().filter_map(|i| i.track_id.tidal_id()).collect()
}

async fn eventually(what: &str, check: impl Fn() -> bool) {
    for _ in 0..800 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// The next report matching `wanted` (others are skipped), within 5 s.
async fn report(
    rx: &std_mpsc::Receiver<RenderReport>,
    wanted: impl Fn(&RenderReport) -> bool,
) -> RenderReport {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        while let Ok(report) = rx.try_recv() {
            if wanted(&report) {
                return report;
            }
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no matching report within 5 s");
}

/// Every report that arrives within `window`.
async fn reports_for(rx: &std_mpsc::Receiver<RenderReport>, window: Duration) -> Vec<RenderReport> {
    tokio::time::sleep(window).await;
    rx.try_iter().collect()
}

fn is_status(report: &RenderReport) -> bool {
    matches!(report, RenderReport::Status { .. })
}

fn is_current(index: usize) -> impl Fn(&RenderReport) -> bool {
    move |r| matches!(r, RenderReport::Current(item) if item.index == index)
}

fn notes_of(renderer: &ConnectRenderer) -> tokio::sync::mpsc::UnboundedReceiver<CastNote> {
    renderer.take_notes().expect("notes once")
}

fn drain_notes(notes: &mut tokio::sync::mpsc::UnboundedReceiver<CastNote>) -> Vec<CastNote> {
    let mut out = Vec::new();
    while let Ok(note) = notes.try_recv() {
        out.push(note);
    }
    out
}

impl Rig {
    async fn connect(&self) -> ConnectRenderer {
        self.connect_with(options(&self.certs)).await
    }

    async fn connect_with(&self, options: CastOptions) -> ConnectRenderer {
        connect_to(
            target_at(&self.fake),
            self.client.clone(),
            Quality::Lossless,
            Reports::Test(self.tx.clone()),
            options,
        )
        .await
        .expect("connect")
    }

    /// Connects and loads `items` from `start`, as `Engine::start_render`
    /// does (load, then the repeat), until the device has the queue.
    async fn cast(&self, items: &[QueueItem], start: usize, play: bool) -> ConnectRenderer {
        self.cast_with(options(&self.certs), items, start, play)
            .await
    }

    async fn cast_with(
        &self,
        options: CastOptions,
        items: &[QueueItem],
        start: usize,
        play: bool,
    ) -> ConnectRenderer {
        let renderer = self.connect_with(options).await;
        renderer.load(&rq(items, 1, Some(start)), start, 0, play);
        renderer.set_repeat(EngineRepeat::Off);
        wait_phase(&renderer, CastPhase::Casting).await;
        renderer
    }

    /// From now on the fake keeps its own copy of the cloud queue, as the
    /// bench receiver does ([`QueueModel`]); it holds `held` now.
    fn model_device(&self, delay_ms: u64, silent_after_refusal: bool, held: Vec<String>) {
        let cloud = self.cloud.clone();
        self.fake.model_queue(
            QueueModel {
                lookup: Arc::new(move |id: &str| {
                    cloud
                        .0
                        .lock()
                        .unwrap()
                        .queues
                        .get(id)
                        .map(|q| q.items.iter().map(|(i, _)| i.clone()).collect())
                        .unwrap_or_default()
                }),
                delay: Duration::from_millis(delay_ms),
                silent_after_refusal,
            },
            held,
        );
    }
}

/// The rig's options with a 1 s command timeout, so an unanswered command
/// fails within a test.
fn quick(certs: &Certs) -> CastOptions {
    let mut options = options(certs);
    options.session.timing.command_timeout = Duration::from_secs(1);
    options
}

/// The engine starting a new list while casting (`PlayTracks`): the new
/// revision, then a select of its first item.
fn play_new(renderer: &ConnectRenderer, items: &[QueueItem], rev: u64) {
    play_new_at(renderer, items, rev, 0);
}

/// The same, starting at `at` (a shuffled play starts anywhere).
fn play_new_at(renderer: &ConnectRenderer, items: &[QueueItem], rev: u64, at: usize) {
    renderer.queue_changed(&rq(items, rev, Some(at)));
    renderer.select(&RenderItem {
        index: at,
        rev,
        track_id: items[at].track_id.clone(),
    });
}

/// *Play next* of track `id` and a click on it at once: an edit that keeps
/// the device's item (the first), then a select of the new one.
fn play_next_now(renderer: &ConnectRenderer, items: &mut Vec<QueueItem>, id: u64, rev: u64) {
    items.insert(1, track(id));
    renderer.queue_changed(&rq(items, rev, Some(0)));
    renderer.select(&RenderItem {
        index: 1,
        rev,
        track_id: TrackRef::tidal(id),
    });
}

fn failures(notes: &mut tokio::sync::mpsc::UnboundedReceiver<CastNote>) -> Vec<CastNote> {
    drain_notes(notes)
        .into_iter()
        .filter(|n| matches!(n, CastNote::CommandFailed { .. }))
        .collect()
}

fn errors(reports: &[RenderReport]) -> Vec<&RenderReport> {
    reports
        .iter()
        .filter(|r| matches!(r, RenderReport::Error { .. }))
        .collect()
}

async fn wait_phase(renderer: &ConnectRenderer, phase: CastPhase) {
    let rx = renderer.phase();
    eventually(&format!("phase {phase:?}"), || *rx.borrow() == phase).await;
}

/// The engine's TIDAL items reached the cloud, in order.
async fn mirrored(rig: &Rig, items: &[QueueItem]) {
    let want = castable_media(items);
    let cloud = rig.cloud.clone();
    eventually(&format!("cloud == {want:?}"), || cloud.media() == want).await;
}

// ---- connect and load ----

#[tokio::test]
async fn load_creates_the_queue_from_tidal_items_only_and_counts_the_local_ones() {
    let rig = rig().await;
    let items = vec![track(1), local("a"), track(2), local("b"), track(3)];
    let renderer = rig.connect().await;
    let mut notes = notes_of(&renderer);
    assert_eq!(*renderer.phase().borrow(), CastPhase::Loading);
    renderer.load(&rq(&items, 1, Some(2)), 2, 4_000, true);
    renderer.set_repeat(EngineRepeat::All);
    wait_phase(&renderer, CastPhase::Casting).await;
    assert_eq!(rig.cloud.media(), vec![1, 2, 3]);
    assert_eq!(rig.cloud.count("POST"), 1);
    let load = rig.fake.last("loadCloudQueue").expect("loaded");
    assert_eq!(load["currentMediaInfo"]["mediaId"], "2");
    assert_eq!(load["currentMediaInfo"]["metadata"]["title"], "Song 2");
    assert_eq!(load["position"], 4_000);
    assert_eq!(load["autoplay"], true);
    assert_eq!(
        load["queueInfo"]["repeatMode"], "all",
        "the load carries the repeat set before it"
    );
    assert_eq!(
        rig.fake.count("setRepeatMode"),
        0,
        "nothing before the queue is loaded"
    );
    let cloud_items = rig.cloud.items();
    assert_eq!(
        load["currentMediaInfo"]["itemId"],
        cloud_items[1].0.as_str()
    );
    // The device plays; its echo of the loaded item is not a `Current` (the
    // engine is there already, and under repeat one it would be a replay).
    report(&rig.reports, |r| {
        matches!(r, RenderReport::Status { playing: true, .. })
    })
    .await;
    let later = reports_for(&rig.reports, Duration::from_millis(100)).await;
    assert!(
        later.iter().all(|r| !matches!(r, RenderReport::Current(_))),
        "{later:?}"
    );
    let first = drain_notes(&mut notes);
    assert_eq!(
        first
            .iter()
            .filter(|n| matches!(n, CastNote::LocalSkipped { .. }))
            .collect::<Vec<_>>(),
        vec![&CastNote::LocalSkipped { count: 2 }]
    );
    // The map: every cloud item to its engine index.
    let map = renderer.map();
    let indexes: Vec<usize> = map.iter().map(|(_, e)| e.as_ref().unwrap().index).collect();
    assert_eq!(indexes, vec![0, 2, 4]);
    // Later edits do not count Local items again.
    let more = [items.clone(), vec![local("c")]].concat();
    renderer.queue_changed(&rq(&more, 2, Some(2)));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(drain_notes(&mut notes)
        .iter()
        .all(|n| !matches!(n, CastNote::LocalSkipped { .. })));
}

#[tokio::test]
async fn an_explicit_play_follows_a_load_without_playing() {
    let rig = rig().await;
    rig.fake.state.no_autoplay.store(true, Ordering::SeqCst);
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let fake = &rig.fake;
    eventually("the fallback play", || fake.count("play") == 1).await;
    // Until it plays, the device's PAUSED reads as still starting, never as
    // paused.
    let seen = reports_for(&rig.reports, Duration::from_millis(200)).await;
    let statuses: Vec<(bool, bool)> = seen
        .iter()
        .filter_map(|r| match r {
            RenderReport::Status {
                playing, buffering, ..
            } => Some((*playing, *buffering)),
            _ => None,
        })
        .collect();
    assert_eq!(
        statuses,
        vec![(true, true), (true, true), (true, false)],
        "BUFFERING, PAUSED, then the fallback's PLAYING"
    );
    drop(renderer);

    // A device that starts by itself gets no extra play.
    let rig = rig_with(Some(unix_now() + 3_600)).await;
    let _renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(rig.fake.count("play"), 0);
}

#[tokio::test]
async fn a_paused_handover_loads_paused_and_sends_no_play() {
    let rig = rig().await;
    let _renderer = rig.cast(&tracks([1, 2]), 1, false).await;
    assert_eq!(rig.fake.last("loadCloudQueue").unwrap()["autoplay"], false);
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert_eq!(rig.fake.count("play"), 0);
}

#[tokio::test]
async fn a_failed_create_or_a_refused_load_is_load_failed() {
    let rig = rig().await;
    rig.cloud.set(|s| s.fail_create = Some(500));
    let renderer = rig.connect().await;
    renderer.load(&rq(&tracks([1, 2]), 1, Some(0)), 0, 0, true);
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "load_failed"),
        "{failed:?}"
    );
    wait_phase(&renderer, CastPhase::Ended(EndReason::LoadFailed)).await;
    assert_eq!(rig.fake.count("loadCloudQueue"), 0);

    let rig = rig_with(Some(unix_now() + 3_600)).await;
    rig.fake.set_code("loadCloudQueue", 7);
    let renderer = rig.connect().await;
    let mut notes = notes_of(&renderer);
    renderer.load(&rq(&tracks([1, 2]), 1, Some(0)), 0, 0, true);
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "load_failed"),
        "{failed:?}"
    );
    wait_phase(&renderer, CastPhase::Ended(EndReason::LoadFailed)).await;
    assert!(drain_notes(&mut notes).contains(&CastNote::CommandFailed {
        command: "loadCloudQueue",
        code: 7
    }));
}

/// A connection dies with the runtime that opened it, and a request on it too. The cast's
/// runtime ends with the cast, so nothing else may use its connections: a switch to another
/// device failed now and then, when the next cast's first request was on one of the last's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cast_that_ends_takes_no_request_of_the_apps_with_it() {
    let rig = rig().await;
    let favorites = "/users/1/favorites/tracks";
    Mock::given(method("POST"))
        .and(path(favorites))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(400)))
        .mount(&rig.server)
        .await;
    let renderer = rig.cast(&tracks(1..=3), 0, true).await;

    let client = rig.client.clone();
    let added = tokio::spawn(async move {
        let track = [("trackIds", "1".to_string())];
        client.post_form(favorites, &track).await
    });
    // The server has the request and is still busy with it.
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!added.is_finished());
    drop(renderer);
    added.await.unwrap().expect("the favorite is added");
}

#[tokio::test]
async fn a_certificate_from_elsewhere_fails_the_connect_with_nothing_sent() {
    let rig = rig().await;
    rig.fake
        .swap_cert(&rig.certs.rogue_leaf, &rig.certs.rogue_key);
    let err = connect_to(
        target_at(&rig.fake),
        rig.client.clone(),
        Quality::Lossless,
        Reports::Test(rig.tx.clone()),
        options(&rig.certs),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "certificate_rejected");
    assert!(rig.fake.commands().is_empty());
    assert_eq!(rig.cloud.count("POST"), 0);
}

// ---- transport and reports ----

#[tokio::test]
async fn each_call_sends_its_message_and_volume_is_never_echoed() {
    let rig = rig().await;
    rig.fake.state.no_volume_echo.store(true, Ordering::SeqCst);
    let items = tracks([1, 2, 3]);
    let renderer = rig.cast(&items, 0, true).await;
    report(&rig.reports, is_status).await;
    let mut notes = notes_of(&renderer);
    let before = rig.fake.commands().len();
    renderer.pause();
    renderer.play();
    renderer.seek(30_000);
    renderer.set_volume(0.3);
    renderer.set_repeat(EngineRepeat::One);
    renderer.select(&RenderItem {
        index: 2,
        rev: 1,
        track_id: TrackRef::tidal(3),
    });
    let fake = &rig.fake;
    eventually("six commands", || fake.commands().len() >= before + 6).await;
    let sent: Vec<String> = rig.fake.commands()[before..].to_vec();
    assert_eq!(
        sent,
        [
            "pause",
            "play",
            "seek",
            "setVolume",
            "setRepeatMode",
            "selectQueueItem"
        ]
    );
    assert_eq!(rig.fake.last("seek").unwrap()["position"], 30_000);
    assert_eq!(rig.fake.last("setVolume").unwrap()["level"], 0.3);
    assert_eq!(rig.fake.last("setRepeatMode").unwrap()["repeatMode"], "one");
    let select = rig.fake.last("selectQueueItem").unwrap();
    assert_eq!(select["mediaInfo"]["mediaId"], "3");
    assert_eq!(
        select["mediaInfo"]["itemId"],
        rig.cloud.items()[2].0.as_str()
    );
    // No volume report of our own, and none from a device that does not
    // echo (the WiiM).
    let after = reports_for(&rig.reports, Duration::from_millis(300)).await;
    assert!(
        after.iter().all(|r| !matches!(r, RenderReport::Volume(_))),
        "{after:?}"
    );
    // The device's own report moves the engine's volume.
    rig.fake.send(fixture("device_status"));
    assert_eq!(
        report(&rig.reports, |r| matches!(r, RenderReport::Volume(_))).await,
        RenderReport::Volume(0.2)
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(drain_notes(&mut notes).contains(&CastNote::VolumeReported {
        level: 0.2,
        mute: Some(false)
    }));
}

#[tokio::test]
async fn a_level_the_device_has_is_not_sent_again() {
    let rig = rig().await;
    rig.fake.state.no_volume_echo.store(true, Ordering::SeqCst);
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let levels = || -> Vec<f32> {
        rig.fake
            .state
            .received
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m["command"] == "setVolume")
            .map(|m| m["level"].as_f64().unwrap() as f32)
            .collect()
    };
    // The slider's release repeats the drag's last level (the bench: 0.52
    // three times, 0.22 twice).
    for level in [0.52, 0.52, 0.52, 0.22, 0.22] {
        renderer.set_volume(level);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let fake = &rig.fake;
    eventually("two levels", || fake.count("setVolume") == 2).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(levels(), vec![0.52, 0.22]);
    // The device moved by itself (its own knob): the level goes again.
    rig.fake.send(fixture("device_status"));
    report(&rig.reports, |r| *r == RenderReport::Volume(0.2)).await;
    renderer.set_volume(0.22);
    eventually("the level again", || fake.count("setVolume") == 3).await;
    assert_eq!(levels(), vec![0.52, 0.22, 0.22]);
}

#[tokio::test]
async fn the_volume_reported_at_the_session_start_reaches_the_engine() {
    let rig = rig().await;
    rig.fake
        .state
        .on_start
        .lock()
        .unwrap()
        .push(serde_json::from_str(&fixture("device_status")).unwrap());
    let _renderer = rig.connect().await;
    assert_eq!(
        report(&rig.reports, |r| matches!(r, RenderReport::Volume(_))).await,
        RenderReport::Volume(0.2)
    );
}

#[tokio::test]
async fn current_is_reported_once_per_item_start() {
    let rig = rig().await;
    let items = tracks([1, 2, 3]);
    let _renderer = rig.cast(&items, 0, true).await;
    report(&rig.reports, is_status).await;
    let ids = rig.cloud.items();
    let media = |i: usize, custom: bool| {
        let mut m = json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": ids[i].0, "mediaId": ids[i].1, "mediaType": 0}});
        if custom {
            m["mediaInfo"]["customData"] = json!("{}");
        }
        m.to_string()
    };
    // The WiiM sends each item twice.
    rig.fake.send(media(1, false));
    rig.fake.send(media(1, true));
    let got = reports_for(&rig.reports, Duration::from_millis(300)).await;
    let currents: Vec<usize> = got
        .iter()
        .filter_map(|r| match r {
            RenderReport::Current(item) => Some(item.index),
            _ => None,
        })
        .collect();
    assert_eq!(currents, vec![1]);
    // Played on, then the same item again (repeat one): a new start.
    rig.fake.send(json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING", "progress": 150_000}).to_string());
    rig.fake.send(media(1, false));
    report(&rig.reports, is_status).await;
}

#[tokio::test]
async fn statuses_map_to_the_engines_status() {
    let rig = rig().await;
    let _renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    let status = |state: &str, progress: u64| {
        json!({"command": "notifyPlayerStatusChanged", "playerState": state, "progress": progress})
            .to_string()
    };
    rig.fake.send(status("BUFFERING", 1_000));
    assert_eq!(
        report(&rig.reports, |r| matches!(
            r,
            RenderReport::Status {
                progress_ms: 1_000,
                ..
            }
        ))
        .await,
        RenderReport::Status {
            playing: true,
            buffering: true,
            progress_ms: 1_000,
            duration_ms: 200_000
        }
    );
    rig.fake.send(status("PAUSED", 2_000));
    assert_eq!(
        report(&rig.reports, |r| matches!(
            r,
            RenderReport::Status {
                progress_ms: 2_000,
                ..
            }
        ))
        .await,
        RenderReport::Status {
            playing: false,
            buffering: false,
            progress_ms: 2_000,
            duration_ms: 200_000
        }
    );
}

#[tokio::test]
async fn the_end_of_the_queue_is_ended_on_the_last_item_only() {
    let rig = rig().await;
    let status = |state: &str, progress: u64| {
        json!({"command": "notifyPlayerStatusChanged", "playerState": state, "progress": progress})
            .to_string()
    };
    // Not the last item: a stop is just a stop.
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.send(status("STOPPED", 0));
    let got = reports_for(&rig.reports, Duration::from_millis(300)).await;
    assert!(!got.contains(&RenderReport::Ended), "{got:?}");
    drop(renderer);

    // The last item, repeat off: STOPPED after playing is the end.
    let rig = rig_with(Some(unix_now() + 3_600)).await;
    let _renderer = rig.cast(&tracks([1, 2]), 1, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.send(status("PLAYING", 10_000));
    rig.fake.send(status("STOPPED", 0));
    report(&rig.reports, |r| *r == RenderReport::Ended).await;

    // PAUSED after playing to the end counts too.
    let rig = rig_with(Some(unix_now() + 3_600)).await;
    let _renderer = rig.cast(&tracks([1, 2]), 1, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.send(status("PLAYING", 198_500));
    rig.fake.send(status("PAUSED", 198_700));
    report(&rig.reports, |r| *r == RenderReport::Ended).await;
}

#[tokio::test]
async fn failed_transport_commands_are_not_responding_at_most_once_a_minute() {
    let rig = rig().await;
    rig.fake.set_code("pause", 5);
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let mut notes = notes_of(&renderer);
    renderer.pause();
    renderer.pause();
    renderer.pause();
    let fake = &rig.fake;
    eventually("three pauses", || fake.count("pause") == 3).await;
    let got = reports_for(&rig.reports, Duration::from_millis(300)).await;
    let errors: Vec<&RenderReport> = got
        .iter()
        .filter(|r| matches!(r, RenderReport::Error { .. }))
        .collect();
    assert_eq!(errors.len(), 1, "{got:?}");
    assert!(
        matches!(errors[0], RenderReport::Error { code, message } if code == "not_responding" && message.contains(NAME))
    );
    let failed: Vec<CastNote> = drain_notes(&mut notes)
        .into_iter()
        .filter(|n| matches!(n, CastNote::CommandFailed { .. }))
        .collect();
    assert_eq!(
        failed,
        vec![
            CastNote::CommandFailed {
                command: "pause",
                code: 5
            };
            3
        ]
    );
}

#[tokio::test]
async fn a_server_error_is_retried_once_then_ends_the_cast() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    let mut notes = notes_of(&renderer);
    rig.fake.send(fixture("content_server_error"));
    let fake = &rig.fake;
    eventually("the retry", || {
        fake.count("updateServerInfo") == 1 && fake.count("loadCloudQueue") == 2
    })
    .await;
    let reload = rig.fake.last("loadCloudQueue").unwrap();
    assert_eq!(
        reload["queueInfo"]["queueId"],
        rig.fake
            .state
            .received
            .lock()
            .unwrap()
            .iter()
            .find(|m| m["command"] == "loadCloudQueue")
            .unwrap()["queueInfo"]["queueId"],
        "the same queue"
    );
    // The same burst does not count twice.
    rig.fake.send(fixture("queue_server_error"));
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    rig.fake.send(fixture("content_server_error"));
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "server_error"),
        "{failed:?}"
    );
    wait_phase(&renderer, CastPhase::Ended(EndReason::ServerError)).await;
    let kinds: Vec<_> = drain_notes(&mut notes)
        .into_iter()
        .filter_map(|n| match n {
            CastNote::ServerError { kind, error } => Some((kind, error.status)),
            _ => None,
        })
        .collect();
    assert_eq!(kinds.len(), 3, "{kinds:?}");
    assert_eq!(kinds[0], (crate::ServerErrorKind::Content, Some(401)));
}

/// T66: the device ending the session itself ends the cast as `device_ended`, and its
/// `notifySessionEnded`'s `suspended` key (as sent, `None` when absent) is noted before
/// the phase moves, so the app logs it with the end.
#[tokio::test]
async fn the_device_ending_the_session_notes_its_suspended_key_first() {
    for (suspended, want) in [(json!(true), Some(true)), (Value::Null, None)] {
        let rig = rig().await;
        let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
        let mut notes = notes_of(&renderer);
        let mut ended = json!({"command": "notifySessionEnded", "sessionId": FAKE_SESSION});
        if !suspended.is_null() {
            ended["suspended"] = suspended;
        }
        rig.fake.send(ended.to_string());
        let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
        assert!(
            matches!(failed, RenderReport::Error { ref code, .. } if code == "device_ended"),
            "{failed:?}"
        );
        wait_phase(&renderer, CastPhase::Ended(EndReason::DeviceEnded)).await;
        // Sent before the phase moved: already there once it has.
        let noted: Vec<_> = drain_notes(&mut notes)
            .into_iter()
            .filter_map(|n| match n {
                CastNote::DeviceEnded { suspended } => Some(suspended),
                _ => None,
            })
            .collect();
        assert_eq!(noted, [want]);
    }
}

// ---- the mirror ----

#[tokio::test]
async fn every_edit_kind_is_mirrored_and_followed_by_a_refresh() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast(&items, 0, true).await;
    let mut rev = 1;
    let mut push = |items: &[QueueItem], current: Option<usize>| {
        rev += 1;
        renderer.queue_changed(&rq(items, rev, current));
    };
    let fake = &rig.fake;
    let cloud = rig.cloud.clone();
    let writes = || {
        ["PUT", "PATCH", "DELETE item"]
            .iter()
            .map(|w| cloud.count(w))
            .sum::<usize>()
    };

    // Enqueue.
    items.push(track(4));
    push(&items, Some(0));
    mirrored(&rig, &items).await;
    assert_eq!(rig.cloud.count("PUT"), 1);
    eventually("a refresh", || fake.count("refreshQueue") == 1).await;
    assert_eq!(
        rig.fake.last("refreshQueue").unwrap()["queueId"],
        rig.fake.last("loadCloudQueue").unwrap()["queueInfo"]["queueId"]
    );
    // Play next.
    items.insert(1, track(9));
    push(&items, Some(0));
    mirrored(&rig, &items).await;
    assert_eq!(rig.cloud.count("PUT"), 2);
    // Insert at the front (before the current item).
    items.insert(0, track(8));
    push(&items, Some(1));
    mirrored(&rig, &items).await;
    // Remove.
    items.remove(3);
    push(&items, Some(1));
    mirrored(&rig, &items).await;
    assert_eq!(rig.cloud.count("DELETE item"), 1);
    // Reorder.
    let moved = items.remove(4);
    items.insert(1, moved);
    push(&items, Some(2));
    mirrored(&rig, &items).await;
    assert_eq!(rig.cloud.count("PATCH"), 1);
    // Shuffle on and off: reorders.
    let before = items.clone();
    items.reverse();
    push(&items, Some(0));
    mirrored(&rig, &items).await;
    push(&before, Some(0));
    mirrored(&rig, &before).await;
    items = before;
    // A Local item is never written.
    let w = writes();
    items.push(local("x"));
    push(&items, Some(0));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(writes(), w);
    // Clear: the cloud keeps what it had (the engine pauses the device).
    push(&[], None);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(writes(), w);
    assert_eq!(rig.cloud.count("POST"), 1, "edits, not a new queue");
    let refreshes = rig.fake.count("refreshQueue");
    assert!(refreshes >= 7, "{refreshes}");
    // A new play of a short list drops the device's item: a new queue, not
    // edits and a refresh (T67c).
    let fresh = tracks([20, 21]);
    push(&fresh, Some(0));
    mirrored(&rig, &fresh).await;
    assert_eq!(rig.cloud.count("POST"), 2, "a new queue");
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["currentMediaInfo"]["mediaId"],
        "20"
    );
    assert_eq!(rig.fake.count("refreshQueue"), refreshes);
    // The map follows the newest revision.
    let map = renderer.map();
    assert_eq!(
        map.iter()
            .map(|(_, e)| e.as_ref().unwrap().index)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert!(map.iter().all(|(_, e)| e.as_ref().unwrap().rev == rev));
}

#[tokio::test]
async fn revisions_in_a_burst_are_coalesced() {
    let rig = rig().await;
    let mut items = tracks([1, 2]);
    let renderer = rig.cast(&items, 0, true).await;
    for (rev, id) in (2..7).zip(10..15) {
        items.push(track(id));
        renderer.queue_changed(&rq(&items, rev, Some(0)));
    }
    mirrored(&rig, &items).await;
    assert_eq!(
        rig.cloud.count("PUT"),
        1,
        "one write for the newest revision"
    );
    let fake = &rig.fake;
    eventually("one refresh", || fake.count("refreshQueue") == 1).await;
}

#[tokio::test]
async fn a_select_waits_for_its_item_to_be_written() {
    let rig = rig().await;
    let mut items = tracks([1, 2]);
    let renderer = rig.cast(&items, 0, true).await;
    // Play next, then Next at once: the select names an item of the new
    // revision, which the mirror writes first.
    items.insert(1, track(7));
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    renderer.select(&RenderItem {
        index: 1,
        rev: 2,
        track_id: TrackRef::tidal(7),
    });
    renderer.pause();
    let fake = &rig.fake;
    eventually("the select", || fake.count("selectQueueItem") == 1).await;
    let select = rig.fake.last("selectQueueItem").unwrap();
    assert_eq!(select["mediaInfo"]["mediaId"], "7");
    eventually("the pause", || fake.count("pause") == 1).await;
    let commands = rig.fake.commands();
    let at = |c: &str| commands.iter().position(|x| x == c).unwrap();
    assert!(at("refreshQueue") < at("selectQueueItem"));
    assert!(at("selectQueueItem") < at("pause"), "{commands:?}");
}

// ---- a new list while casting (the bench, 2026-12-01) ----
//
// The bench receiver reads the cloud queue after a load or refresh arrives
// and refuses (1003) a select of an item its copy does not have yet; after
// such a refusal it once left the load (and once a refresh) unanswered while
// it did take the new queue. `QueueModel` plays that device.

/// The cloud item ids the device holds now (the one queue there is).
fn cloud_ids(rig: &Rig) -> Vec<String> {
    rig.cloud.items().into_iter().map(|(id, _)| id).collect()
}

#[tokio::test]
async fn a_new_album_that_recreates_the_queue_is_loaded_at_its_first_item_with_no_select() {
    let rig = rig().await;
    let first = tracks(1..=60);
    let renderer = rig.cast_with(quick(&rig.certs), &first, 0, true).await;
    mirrored(&rig, &first).await;
    let mut notes = notes_of(&renderer);
    rig.model_device(200, true, cloud_ids(&rig));
    let album = tracks(101..=112);
    play_new(&renderer, &album, 2);
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    let load = rig.fake.last("loadCloudQueue").unwrap();
    assert_eq!(load["currentMediaInfo"]["mediaId"], "101");
    assert_eq!(load["position"], 0);
    assert_eq!(load["autoplay"], true);
    // Past the command timeout: still casting, nothing refused or failed.
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    assert_eq!(
        rig.fake.count("selectQueueItem"),
        0,
        "the load is the select"
    );
    assert_eq!(rig.fake.state.refused_selects.load(Ordering::SeqCst), 0);
    assert_eq!(failures(&mut notes), vec![]);
    mirrored(&rig, &album).await;
}

/// The bench run of 2026-12-01 (T67c): a 4-track album casting, then a new
/// list that is a few edits only (one page of inserts, four removals) but
/// drops the item the device plays. As edits, the device refused the
/// `refreshQueue` (1003), failed its own read and refused everything after.
#[tokio::test]
async fn a_new_list_that_drops_the_devices_item_recreates_the_queue_with_no_refresh() {
    let rig = rig().await;
    let renderer = rig
        .cast_with(quick(&rig.certs), &tracks(1..=4), 0, true)
        .await;
    let mut notes = notes_of(&renderer);
    rig.model_device(200, true, cloud_ids(&rig));
    // Started with *Shuffle*: anywhere in the list.
    let list = tracks(201..=260);
    play_new_at(&renderer, &list, 2, 7);
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    let load = rig.fake.last("loadCloudQueue").unwrap();
    assert_eq!(load["currentMediaInfo"]["mediaId"], "208");
    assert_eq!(load["position"], 0);
    assert_eq!(load["autoplay"], true);
    mirrored(&rig, &list).await;
    // Past the command timeout: still casting, nothing refused or failed.
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    assert_eq!(rig.cloud.count("POST"), 2, "a new queue");
    assert_eq!(rig.cloud.count("DELETE item"), 0, "no edits");
    assert_eq!(rig.fake.count("refreshQueue"), 0);
    assert_eq!(
        rig.fake.count("selectQueueItem"),
        0,
        "the load is the select"
    );
    assert_eq!(rig.fake.state.refused_refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(rig.fake.state.refused_selects.load(Ordering::SeqCst), 0);
    assert_eq!(failures(&mut notes), vec![]);
}

/// The bench's own sizes: 4 tracks, then a 291-track playlist (three pages
/// of inserts): a new queue from its first page at the current item, and
/// the rest as inserts the device takes with a refresh.
#[tokio::test]
async fn a_long_new_list_is_loaded_from_a_new_queue_then_refreshed_with_its_rest() {
    let rig = rig().await;
    let renderer = rig
        .cast_with(quick(&rig.certs), &tracks(1..=4), 0, true)
        .await;
    let mut notes = notes_of(&renderer);
    rig.model_device(200, true, cloud_ids(&rig));
    let list = tracks(1_001..=1_291);
    play_new_at(&renderer, &list, 2, 150);
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["currentMediaInfo"]["mediaId"],
        "1151"
    );
    mirrored(&rig, &list).await;
    eventually("the refresh", || fake.count("refreshQueue") >= 1).await;
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    assert_eq!(rig.cloud.count("POST"), 2, "a new queue");
    assert_eq!(rig.fake.count("selectQueueItem"), 0);
    assert_eq!(rig.fake.state.refused_refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(failures(&mut notes), vec![]);
    let commands = rig.fake.commands();
    let reload = commands
        .iter()
        .rposition(|c| c == "loadCloudQueue")
        .unwrap();
    let refresh = commands.iter().position(|c| c == "refreshQueue").unwrap();
    assert!(reload < refresh, "{commands:?}");
}

/// What must stay edits under the bench's model: *play next*, *add*, a
/// removal of another row, a move, shuffle on and off. One queue, one load,
/// a refresh each, nothing refused.
#[tokio::test]
async fn edits_that_keep_the_devices_item_stay_edits_and_refreshes() {
    let rig = rig().await;
    let mut items = tracks(1..=4);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    rig.model_device(100, true, cloud_ids(&rig));
    let mut rev = 1;
    let mut refreshes = 0;
    let mut step = |items: &[QueueItem], current: usize| {
        rev += 1;
        refreshes += 1;
        renderer.queue_changed(&rq(items, rev, Some(current)));
        refreshes
    };
    let fake = &rig.fake;
    // Play next.
    items.insert(1, track(9));
    let n = step(&items, 0);
    mirrored(&rig, &items).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    // Add to the end.
    items.push(track(10));
    let n = step(&items, 0);
    mirrored(&rig, &items).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    // Remove another row.
    items.remove(3);
    let n = step(&items, 0);
    mirrored(&rig, &items).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    // Move.
    let moved = items.remove(4);
    items.insert(2, moved);
    let n = step(&items, 0);
    mirrored(&rig, &items).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    // Shuffle on (the current item first, as the engine does), then off.
    let before = items.clone();
    let mut shuffled = items.clone();
    shuffled[1..].reverse();
    let n = step(&shuffled, 0);
    mirrored(&rig, &shuffled).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    let n = step(&before, 0);
    mirrored(&rig, &before).await;
    eventually("a refresh", || fake.count("refreshQueue") == n).await;
    let later = reports_for(&rig.reports, Duration::from_millis(300)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(rig.cloud.count("POST"), 1, "edits, not a new queue");
    assert_eq!(rig.fake.count("loadCloudQueue"), 1);
    assert_eq!(rig.fake.state.refused_refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(failures(&mut notes), vec![]);
}

/// A refresh the device refuses (1003: the item it plays is not in the
/// queue it read) is no "didn't respond": the device answered, and is
/// loaded again at its item so its copy is the cloud's.
#[tokio::test]
async fn a_refresh_refused_for_the_devices_item_reloads_it_without_an_error() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    let ids = cloud_ids(&rig);
    rig.model_device(100, false, ids.clone());
    // The device moved to the second item without saying so; the engine
    // removes that row.
    rig.fake.set_playing(&ids[1]);
    items.remove(1);
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(rig.fake.state.refused_refreshes.load(Ordering::SeqCst), 1);
    let reload = rig.fake.last("loadCloudQueue").unwrap();
    assert_eq!(reload["currentMediaInfo"]["itemId"], ids[0].as_str());
    let later = reports_for(&rig.reports, Duration::from_millis(500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    assert_eq!(
        failures(&mut notes),
        vec![CastNote::CommandFailed {
            command: "refreshQueue",
            code: 1003
        }]
    );
}

#[tokio::test]
async fn an_added_item_is_selected_once_the_device_took_the_refresh() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    rig.model_device(300, true, cloud_ids(&rig));
    play_next_now(&renderer, &mut items, 7, 2);
    let fake = &rig.fake;
    eventually("the select", || fake.count("selectQueueItem") >= 1).await;
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(rig.fake.state.refused_selects.load(Ordering::SeqCst), 0);
    assert_eq!(failures(&mut notes), vec![]);
    assert_eq!(rig.fake.count("selectQueueItem"), 1);
    let select = rig.fake.last("selectQueueItem").unwrap();
    assert_eq!(select["mediaInfo"]["mediaId"], "7");
    assert_eq!(rig.cloud.count("POST"), 1, "edits, not a new queue");
    let commands = rig.fake.commands();
    let at = |c: &str| commands.iter().position(|x| x == c).unwrap();
    assert!(at("refreshQueue") < at("selectQueueItem"), "{commands:?}");
}

#[tokio::test]
async fn an_unanswered_refresh_or_load_counts_once_the_device_shows_the_new_queue() {
    // A refresh: the device re-reads the items and says so, with no result.
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    rig.fake.set_silent("refreshQueue");
    play_next_now(&renderer, &mut items, 7, 2);
    let fake = &rig.fake;
    eventually("the select", || fake.count("selectQueueItem") == 1).await;
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(failures(&mut notes), vec![]);
    drop(renderer);

    // A load: the device plays the new queue, with no result.
    let rig = rig_with(Some(unix_now() + 3_600)).await;
    let first = tracks(1..=60);
    let renderer = rig.cast_with(quick(&rig.certs), &first, 0, true).await;
    mirrored(&rig, &first).await;
    let mut notes = notes_of(&renderer);
    rig.fake.set_silent("loadCloudQueue");
    play_new(&renderer, &tracks(101..=112), 2);
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(*renderer.phase().borrow(), CastPhase::Casting);
    assert_eq!(failures(&mut notes), vec![]);
}

#[tokio::test]
async fn an_unanswered_refresh_or_load_with_no_sign_still_fails() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    rig.fake.ignore("refreshQueue");
    play_next_now(&renderer, &mut items, 7, 2);
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "not_responding"),
        "{failed:?}"
    );
    // The select waited for the refresh, not for ever.
    let fake = &rig.fake;
    eventually("the select", || fake.count("selectQueueItem") == 1).await;
    assert_eq!(
        failures(&mut notes),
        vec![CastNote::CommandFailed {
            command: "refreshQueue",
            code: -1
        }]
    );
    drop(renderer);

    let rig = rig_with(Some(unix_now() + 3_600)).await;
    let first = tracks(1..=60);
    let renderer = rig.cast_with(quick(&rig.certs), &first, 0, true).await;
    mirrored(&rig, &first).await;
    rig.fake.ignore("loadCloudQueue");
    play_new(&renderer, &tracks(101..=112), 2);
    wait_phase(&renderer, CastPhase::Ended(EndReason::LoadFailed)).await;
}

/// A load's notices that come after its result (as the fake's own did on
/// Linux) are the load's: the `notifyQueueChanged` naming the queue is no
/// sign that the device took a refresh of it sent in between, so the select
/// still waits for that refresh, and its silence still fails.
#[tokio::test]
async fn a_loads_late_notice_is_no_sign_of_a_later_refresh() {
    let rig = rig().await;
    *rig.fake.state.load_notice_delay.lock().unwrap() = Some(Duration::from_millis(200));
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    rig.fake.ignore("refreshQueue");
    play_next_now(&renderer, &mut items, 7, 2);
    let fake = &rig.fake;
    eventually("the refresh", || fake.count("refreshQueue") == 1).await;
    // The load's notices, the last of them its PLAYING.
    report(&rig.reports, |r| {
        matches!(
            r,
            RenderReport::Status {
                playing: true,
                buffering: false,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        rig.fake.count("selectQueueItem"),
        0,
        "{:?}",
        fake.commands()
    );
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "not_responding"),
        "{failed:?}"
    );
    eventually("the select", || fake.count("selectQueueItem") == 1).await;
    assert_eq!(
        failures(&mut notes),
        vec![CastNote::CommandFailed {
            command: "refreshQueue",
            code: -1
        }]
    );
}

/// The same late notice with nothing else pending is still the load's: the
/// next refresh, answered only by its own notice, is taken by that.
#[tokio::test]
async fn a_loads_late_notice_with_no_sync_pending_leaves_the_next_sign_alone() {
    let rig = rig().await;
    *rig.fake.state.load_notice_delay.lock().unwrap() = Some(Duration::from_millis(100));
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    report(&rig.reports, |r| {
        matches!(
            r,
            RenderReport::Status {
                playing: true,
                buffering: false,
                ..
            }
        )
    })
    .await;
    rig.fake.set_silent("refreshQueue");
    play_next_now(&renderer, &mut items, 7, 2);
    let fake = &rig.fake;
    eventually("the select", || fake.count("selectQueueItem") == 1).await;
    let later = reports_for(&rig.reports, Duration::from_millis(1_500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(failures(&mut notes), vec![]);
}

#[tokio::test]
async fn a_select_refused_while_the_queue_syncs_is_sent_once_more_after() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast_with(quick(&rig.certs), &items, 0, true).await;
    let mut notes = notes_of(&renderer);
    // The device's copy lags: it lacks the second item until its next read.
    let second = cloud_ids(&rig)[1].clone();
    let held = cloud_ids(&rig)
        .into_iter()
        .filter(|id| *id != second)
        .collect();
    rig.model_device(300, false, held);
    // An enqueue (a refresh on its way), then a click on the second item.
    items.push(track(4));
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    let fake = &rig.fake;
    eventually("the refresh", || fake.count("refreshQueue") == 1).await;
    renderer.select(&RenderItem {
        index: 1,
        rev: 2,
        track_id: TrackRef::tidal(2),
    });
    eventually("the retry", || fake.count("selectQueueItem") == 2).await;
    let later = reports_for(&rig.reports, Duration::from_millis(500)).await;
    assert!(errors(&later).is_empty(), "{later:?}");
    assert_eq!(rig.fake.state.refused_selects.load(Ordering::SeqCst), 1);
    let selects: Vec<Value> = rig
        .fake
        .state
        .received
        .lock()
        .unwrap()
        .iter()
        .filter(|m| m["command"] == "selectQueueItem")
        .cloned()
        .collect();
    assert!(selects
        .iter()
        .all(|s| s["mediaInfo"]["itemId"] == second.as_str()));
    let commands = rig.fake.commands();
    let retry = commands
        .iter()
        .rposition(|c| c == "selectQueueItem")
        .unwrap();
    assert!(
        commands.iter().position(|c| c == "refreshQueue").unwrap() < retry,
        "{commands:?}"
    );
    // The refusal is in the cast log; once retried it is no "didn't respond".
    assert_eq!(
        failures(&mut notes),
        vec![CastNote::CommandFailed {
            command: "selectQueueItem",
            code: 1003
        }]
    );
}

#[tokio::test]
async fn a_stale_etag_recreates_the_queue_and_reloads_the_device() {
    let rig = rig().await;
    let mut items = tracks([1, 2, 3]);
    let renderer = rig.cast(&items, 0, true).await;
    report(&rig.reports, is_status).await;
    rig.cloud.set(|s| s.stale_next_write = true);
    items.push(track(4));
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(rig.cloud.count("POST"), 2);
    mirrored(&rig, &items).await;
    let cloud = rig.cloud.clone();
    eventually("the old queue deleted", || {
        cloud.queue_count() == 1 && cloud.count("DELETE") == 1
    })
    .await;
    let reload = rig.fake.last("loadCloudQueue").unwrap();
    assert_eq!(
        reload["currentMediaInfo"]["mediaId"], "1",
        "at the device's item"
    );
    assert_eq!(
        reload["queueInfo"]["queueId"],
        renderer.queue().unwrap().0.as_str()
    );
}

#[tokio::test]
async fn a_diff_of_more_than_50_operations_recreates_the_queue() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks(1..=60), 0, true).await;
    let fresh = tracks(101..=160);
    renderer.queue_changed(&rq(&fresh, 2, Some(0)));
    mirrored(&rig, &fresh).await;
    assert_eq!(rig.cloud.count("POST"), 2);
    assert_eq!(rig.cloud.count("DELETE item"), 0);
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["currentMediaInfo"]["mediaId"],
        "101"
    );
}

#[tokio::test]
async fn a_long_queue_is_paged_and_its_window_follows_the_device() {
    let rig = rig().await;
    let items = tracks(1..=3_000);
    let renderer = rig.cast(&items, 600, true).await;
    // One page around the item first, then the rest of the window.
    let first = rig
        .fake
        .state
        .received
        .lock()
        .unwrap()
        .iter()
        .find(|m| m["command"] == "loadCloudQueue")
        .cloned()
        .unwrap();
    assert_eq!(first["currentMediaInfo"]["mediaId"], "601");
    let window: Vec<u64> = (501..=1_500).collect();
    let cloud = rig.cloud.clone();
    eventually("the window", || cloud.media() == window).await;
    assert_eq!(rig.cloud.count("POST"), 1);
    assert!(
        rig.cloud.count("PUT") >= 9,
        "pages of 100: {}",
        rig.cloud.count("PUT")
    );
    // The device plays on near the window's end: the window moves.
    let (id, _) = renderer
        .map()
        .into_iter()
        .find(|(_, e)| e.as_ref().unwrap().index == 1_449)
        .unwrap();
    rig.fake.send(
        json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": id, "mediaId": "1450"}})
            .to_string(),
    );
    report(&rig.reports, is_current(1_449)).await;
    let moved: Vec<u64> = (1_350..=2_349).collect();
    eventually("the moved window", || cloud.media() == moved).await;
    let fake = &rig.fake;
    eventually("a re-load at the device's item", || {
        fake.count("loadCloudQueue") == 2
    })
    .await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["currentMediaInfo"]["mediaId"],
        "1450"
    );
}

#[tokio::test]
async fn an_unknown_item_from_the_device_resyncs_the_copy() {
    let rig = rig().await;
    let items = tracks([1, 2, 3]);
    let _renderer = rig.cast(&items, 0, true).await;
    report(&rig.reports, is_status).await;
    // Someone else's controller added an item the copy does not have.
    let stranger = item_id(9_999);
    rig.cloud.set(|s| {
        let q = s.queues.values_mut().next().unwrap();
        q.items.insert(2, (stranger.clone(), "3".into()));
        q.etag += 1;
    });
    rig.fake.send(
        json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": stranger, "mediaId": "3"}})
            .to_string(),
    );
    let RenderReport::Current(item) =
        report(&rig.reports, |r| matches!(r, RenderReport::Current(_))).await
    else {
        unreachable!()
    };
    assert_eq!(item.track_id, TrackRef::tidal(3));
    assert!(rig.cloud.count("GET items") >= 1);
    // The next plan puts the cloud back to the engine's queue.
    mirrored(&rig, &items).await;
}

#[tokio::test]
async fn an_answer_that_lists_no_items_is_read_back() {
    let rig = rig().await;
    rig.cloud.set(|s| s.unlisted_puts = true);
    let mut items = tracks([1, 2]);
    let renderer = rig.cast(&items, 0, true).await;
    items.push(track(3));
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    mirrored(&rig, &items).await;
    let fake = &rig.fake;
    eventually("a refresh", || fake.count("refreshQueue") == 1).await;
    let map = renderer.map();
    assert_eq!(map.len(), 3);
    assert_eq!(map[2].0, rig.cloud.items()[2].0);
}

/// A small deterministic generator.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n.max(1)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn seeded_random_edits_leave_the_cloud_equal_to_the_engines_tidal_items() {
    let (mut recreated, mut edited) = (0, 0);
    for seed in [7_u64, 1_234, 99_991] {
        let rig = rig().await;
        let mut rng = Lcg(seed);
        let mut items: Vec<QueueItem> = (0..8).map(|i| track(1 + i as u64 % 5)).collect();
        let renderer = rig.cast(&items, 0, true).await;
        let mut next_local = 0;
        for rev in 2..42u64 {
            match rng.below(8) {
                0 | 1 => {
                    for _ in 0..1 + rng.below(3) {
                        items.push(track(1 + rng.below(9) as u64));
                    }
                }
                2 => {
                    let at = rng.below(items.len() + 1);
                    items.insert(at, track(1 + rng.below(9) as u64));
                }
                3 if !items.is_empty() => {
                    items.remove(rng.below(items.len()));
                }
                4 if items.len() > 1 => {
                    let from = rng.below(items.len());
                    let moved = items.remove(from);
                    items.insert(rng.below(items.len() + 1), moved);
                }
                5 => {
                    // Shuffle as a reorder.
                    for i in (1..items.len()).rev() {
                        items.swap(i, rng.below(i + 1));
                    }
                }
                6 => {
                    next_local += 1;
                    let at = rng.below(items.len() + 1);
                    items.insert(at, local(&format!("l{next_local}")));
                }
                _ => {
                    if rng.below(4) == 0 {
                        // Now and then a new list (a re-create when long).
                        items = (0..20 + rng.below(50))
                            .map(|_| track(1 + rng.below(30) as u64))
                            .collect();
                    }
                }
            }
            let current = (!items.is_empty()).then(|| rng.below(items.len()));
            renderer.queue_changed(&rq(&items, rev, current));
            tokio::time::sleep(Duration::from_millis(rng.below(40) as u64)).await;
        }
        // One last edit with a TIDAL item, so the final revision has
        // something to map.
        items.push(track(1));
        let last_rev = 42;
        renderer.queue_changed(&rq(&items, last_rev, Some(0)));
        mirrored(&rig, &items).await;
        // The copy takes the last write once its answer is read, a moment
        // after the cloud has it.
        let castable = castable_media(&items).len();
        eventually(&format!("seed {seed}: the copy"), || {
            let map = renderer.map();
            map.len() == castable
                && map
                    .iter()
                    .all(|(_, engine)| engine.as_ref().is_some_and(|e| e.rev == last_rev))
        })
        .await;
        // And the map names each cloud item's engine index at that revision.
        let map = renderer.map();
        assert_eq!(map.len(), castable_media(&items).len());
        for (id, engine) in map {
            let engine = engine.unwrap_or_else(|| panic!("seed {seed}: an unmapped cloud item"));
            assert_eq!(engine.rev, last_rev, "seed {seed}");
            let media = rig
                .cloud
                .items()
                .into_iter()
                .find(|(i, _)| *i == id)
                .unwrap()
                .1;
            assert_eq!(
                items[engine.index].track_id,
                TrackRef::tidal(media.parse().unwrap()),
                "seed {seed}"
            );
        }
        recreated += rig.cloud.count("POST") - 1;
        edited +=
            rig.cloud.count("PUT") + rig.cloud.count("PATCH") + rig.cloud.count("DELETE item");
    }
    assert!(recreated >= 1, "the re-create path ran");
    assert!(edited >= 30, "the edit path ran: {edited}");
}

// ---- lost and found ----

#[tokio::test]
async fn a_lost_device_is_browsed_for_by_id_and_connected_once_more() {
    let rig = rig().await;
    let other = FakeReceiver::start(&rig.certs.leaf, &rig.certs.leaf_key).await;
    let found_at = other.addr;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let mut options = options(&rig.certs);
    options.locator = Locator::new(move |id, _| {
        seen.lock().unwrap().push(id.as_str().to_string());
        Box::pin(async move { Some(found_at) })
    });
    let renderer = rig.connect_with(options).await;
    let mut notes = notes_of(&renderer);
    renderer.load(&rq(&tracks([1, 2]), 1, Some(0)), 0, 0, true);
    wait_phase(&renderer, CastPhase::Casting).await;
    report(&rig.reports, is_status).await;
    // The device moved: its old address refuses.
    rig.fake.state.refuse.store(true, Ordering::SeqCst);
    rig.fake.drop_connection();
    eventually("the new address loaded", || {
        other.count("loadCloudQueue") == 1
    })
    .await;
    wait_phase(&renderer, CastPhase::Casting).await;
    assert_eq!(*asked.lock().unwrap(), vec![TXT_ID.to_string()]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let notes = drain_notes(&mut notes);
    assert_eq!(notes[0], CastNote::SocketLost, "{notes:?}");
    assert!(
        notes.contains(&CastNote::Reconnect {
            attempt: 3,
            ok: false,
            joined: false
        }),
        "{notes:?}"
    );
    assert!(
        notes.contains(&CastNote::Reconnect {
            attempt: 4,
            ok: true,
            joined: false
        }),
        "{notes:?}"
    );
    // Commands go to the new session.
    renderer.pause();
    eventually("pause on the new address", || other.count("pause") == 1).await;
}

#[tokio::test]
async fn a_device_not_found_again_is_lost() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.state.refuse.store(true, Ordering::SeqCst);
    rig.fake.drop_connection();
    report(&rig.reports, |r| *r == RenderReport::Lost).await;
    wait_phase(&renderer, CastPhase::Ended(EndReason::Lost)).await;
    // The handback is the last known item.
    let handback = renderer.stop(false).expect("a handback");
    assert_eq!(handback.item.index, 0);
}

#[tokio::test]
async fn a_reconnect_that_does_not_rejoin_reloads_the_queue() {
    let rig = rig().await;
    rig.fake.state.joined_later.store(false, Ordering::SeqCst);
    let _renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.drop_connection();
    let fake = &rig.fake;
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(rig.cloud.count("POST"), 1, "the same queue");
}

// ---- tokens ----

#[tokio::test]
async fn a_token_change_sends_both_server_infos_and_notes_the_next_state() {
    let rig = rig().await;
    mount_token(&rig.server, Some(3_600)).await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let mut notes = notes_of(&renderer);
    // The load's own states first (`cast` returns on its result; they may
    // come later): the note is about what the device says after the token.
    report(&rig.reports, |r| {
        matches!(
            r,
            RenderReport::Status {
                playing: true,
                buffering: false,
                ..
            }
        )
    })
    .await;
    assert!(rig
        .client
        .ensure_fresh(Duration::from_secs(1_000_000))
        .await
        .unwrap());
    let fake = &rig.fake;
    eventually("updateServerInfo", || fake.count("updateServerInfo") == 1).await;
    let update = rig.fake.last("updateServerInfo").unwrap();
    for info in ["contentServerInfo", "queueServerInfo"] {
        assert_eq!(
            update[info]["authInfo"]["oauthServerInfo"]["authInfo"]["oauthParameters"]
                ["accessToken"],
            FAKE_TOKEN_2
        );
    }
    rig.fake.send(fixture("status_paused"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(drain_notes(&mut notes).contains(&CastNote::TokenRenewed {
        next_state: Some(PlayerState::Paused)
    }));
    // A later load carries the new token.
    rig.cloud.set(|s| s.stale_next_write = true);
    renderer.queue_changed(&rq(&tracks([1, 2, 3]), 2, Some(0)));
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["contentServerInfo"]["authInfo"]
            ["oauthServerInfo"]["authInfo"]["oauthParameters"]["accessToken"],
        FAKE_TOKEN_2
    );
}

#[tokio::test]
async fn a_quality_change_sends_both_server_infos_once_and_later_loads_keep_it() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let quality_of = |message: &Value, info: &str| {
        message[info]["queryParameters"]["audioquality"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(
        quality_of(
            &rig.fake.last("loadCloudQueue").unwrap(),
            "contentServerInfo"
        ),
        oxitide_tidal::stream::tidal_param(Quality::Lossless)
    );
    renderer.set_quality(Quality::Lossless);
    renderer.set_quality(Quality::Max);
    let fake = &rig.fake;
    eventually("updateServerInfo", || fake.count("updateServerInfo") == 1).await;
    let update = rig.fake.last("updateServerInfo").unwrap();
    let max = oxitide_tidal::stream::tidal_param(Quality::Max);
    assert_eq!(quality_of(&update, "contentServerInfo"), max);
    assert_eq!(
        update["contentServerInfo"]["authInfo"]["oauthServerInfo"]["authInfo"]["oauthParameters"]
            ["accessToken"],
        FAKE_TOKEN
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        rig.fake.count("updateServerInfo"),
        1,
        "the unchanged quality sent nothing"
    );
    // A re-load carries it.
    rig.cloud.set(|s| s.stale_next_write = true);
    renderer.queue_changed(&rq(&tracks([1, 2, 3]), 2, Some(0)));
    eventually("the re-load", || fake.count("loadCloudQueue") == 2).await;
    assert_eq!(
        quality_of(
            &rig.fake.last("loadCloudQueue").unwrap(),
            "contentServerInfo"
        ),
        max
    );
}

#[tokio::test]
async fn the_refresh_runs_ahead_of_the_expiry() {
    // 302 s left and a 300 s margin: not due at the start (even across a
    // second boundary), due within two seconds.
    let rig = rig_with(Some(unix_now() + 302)).await;
    let calls = mount_token(&rig.server, Some(3_600)).await;
    let _renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let fake = &rig.fake;
    eventually("the refresh and its update", || {
        calls.load(Ordering::SeqCst) == 1 && fake.count("updateServerInfo") == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the new token is good for an hour"
    );
}

#[tokio::test]
async fn a_refused_refresh_is_signed_out() {
    let rig = rig_with(Some(unix_now() + 302)).await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})))
        .mount(&rig.server)
        .await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let failed = report(&rig.reports, |r| matches!(r, RenderReport::Error { .. })).await;
    assert!(
        matches!(failed, RenderReport::Error { ref code, .. } if code == "signed_out"),
        "{failed:?}"
    );
    wait_phase(&renderer, CastPhase::Ended(EndReason::SignedOut)).await;

    // And at the start, the connect itself refuses.
    let rig = rig_with(None).await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})))
        .mount(&rig.server)
        .await;
    let err = connect_to(
        target_at(&rig.fake),
        rig.client.clone(),
        Quality::Lossless,
        Reports::Test(rig.tx.clone()),
        options(&rig.certs),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "signed_out");
    assert!(
        rig.fake.commands().is_empty(),
        "no session for a signed-out login"
    );
}

#[tokio::test]
async fn with_no_expiry_the_token_is_refreshed_at_the_start_then_on_a_timer() {
    let rig = rig_with(None).await;
    let calls = mount_token(&rig.server, None).await;
    let mut options = options(&rig.certs);
    options.no_expiry_refresh = Duration::from_millis(300);
    let renderer = rig.connect_with(options).await;
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "refreshed before the session"
    );
    renderer.load(&rq(&tracks([1, 2]), 1, Some(0)), 0, 0, true);
    wait_phase(&renderer, CastPhase::Casting).await;
    assert_eq!(
        rig.fake.last("loadCloudQueue").unwrap()["contentServerInfo"]["authInfo"]
            ["oauthServerInfo"]["authInfo"]["oauthParameters"]["accessToken"],
        FAKE_TOKEN_2
    );
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let n = calls.load(Ordering::SeqCst);
    assert!(
        (2..=5).contains(&n),
        "on the 300 ms timer, never in a loop: {n}"
    );
    assert!(rig.fake.count("updateServerInfo") >= 1);
}

// ---- stop and the exit path ----

#[tokio::test]
async fn stop_hands_back_at_once_then_ends_the_session_and_deletes_the_queue() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2, 3]), 1, true).await;
    report(&rig.reports, is_status).await;
    rig.fake.send(json!({"command": "notifyPlayerStatusChanged", "playerState": "PAUSED", "progress": 61_000}).to_string());
    report(&rig.reports, |r| {
        matches!(
            r,
            RenderReport::Status {
                progress_ms: 61_000,
                ..
            }
        )
    })
    .await;
    let started = Instant::now();
    let handback = renderer.stop(false).expect("a handback");
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "no network wait"
    );
    assert_eq!((handback.item.index, handback.progress_ms), (1, 61_000));
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
    assert_eq!(rig.fake.last("endSession").unwrap()["stopCasting"], true);
    let cloud = rig.cloud.clone();
    eventually("the queue deleted", || cloud.queue_count() == 0).await;
    wait_phase(&renderer, CastPhase::Ended(EndReason::Stopped)).await;
    // Dropped inside an async task, with the stop's work done.
    tokio::spawn(async move { drop(renderer) }).await.unwrap();
}

/// How many `oxitide-cast-stop` threads panicked in this test process (a
/// hook that counts them, then passes every panic on as before).
fn cast_stop_panics() -> usize {
    static PANICS: AtomicUsize = AtomicUsize::new(0);
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() == Some("oxitide-cast-stop") {
                PANICS.fetch_add(1, Ordering::SeqCst);
            }
            previous(info);
        }));
    });
    PANICS.load(Ordering::SeqCst)
}

/// T67c: the renderer dropped right after `stop(false)`, on a thread with
/// no runtime (the app drops it wherever the engine lets it go). The stop
/// thread's grace wait used to be built outside the cast's runtime and
/// panic ("no reactor running"), dropping the runtime with the stop's work.
#[tokio::test]
async fn a_renderer_dropped_mid_stop_off_any_runtime_lets_the_stop_finish() {
    let panics = cast_stop_panics();
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    // The device goes quiet on `endSession`: the stop waits the session's
    // end timeout (2 s) before the queue `DELETE`.
    rig.fake.set_silent("endSession");
    renderer.stop(false);
    std::thread::spawn(move || drop(renderer)).join().unwrap();
    let fake = &rig.fake;
    eventually("endSession", || fake.count("endSession") == 1).await;
    assert_eq!(rig.fake.last("endSession").unwrap()["stopCasting"], true);
    let cloud = rig.cloud.clone();
    eventually("the queue deleted", || {
        cloud.count("DELETE") == 1 && cloud.queue_count() == 0
    })
    .await;
    assert_eq!(cast_stop_panics(), panics, "the stop thread panicked");
}

#[tokio::test]
async fn leave_it_playing_sends_neither_end_nor_delete() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    report(&rig.reports, is_status).await;
    renderer.stop(true);
    wait_phase(&renderer, CastPhase::Ended(EndReason::LeftPlaying)).await;
    let closed = &rig.fake.state.closed;
    eventually("the socket dropped", || closed.load(Ordering::SeqCst) >= 1).await;
    assert_eq!(rig.fake.count("endSession"), 0);
    assert_eq!(rig.cloud.queue_count(), 1);
    assert_eq!(rig.cloud.count("DELETE"), 0);
}

#[tokio::test]
async fn end_now_keeps_to_its_budget_against_a_stalled_receiver() {
    let rig = rig().await;
    let renderer = Arc::new(rig.cast(&tracks([1, 2]), 0, true).await);
    rig.fake.set_silent("endSession");
    rig.cloud
        .set(|s| s.delete_delay = Some(Duration::from_secs(3)));
    let queue = renderer.queue().unwrap().0;
    let ending = renderer.clone();
    let (left, took) = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let left = ending.end_now(Duration::from_millis(300));
        (left, started.elapsed())
    })
    .await
    .unwrap();
    assert!(took < Duration::from_millis(450), "{took:?}");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].queue_id, queue);
    assert_eq!(rig.fake.count("endSession"), 1, "endSession went out");
    tokio::spawn(async move { drop(renderer) }).await.unwrap();
}

#[tokio::test]
async fn end_now_deletes_the_queue_when_it_can() {
    let rig = rig().await;
    let renderer = rig.cast(&tracks([1, 2]), 0, true).await;
    let left = tokio::task::spawn_blocking(move || renderer.end_now(Duration::from_millis(300)))
        .await
        .unwrap();
    assert!(left.is_empty());
    assert_eq!(rig.cloud.queue_count(), 0);
}

#[tokio::test]
async fn a_renderer_drops_inside_an_async_task() {
    let rig = rig().await;
    let target = target_at(&rig.fake);
    let client = rig.client.clone();
    let options = options(&rig.certs);
    let tx = rig.tx.clone();
    tokio::spawn(async move {
        let renderer = connect_to(
            target,
            client,
            Quality::Lossless,
            Reports::Test(tx),
            options,
        )
        .await
        .unwrap();
        renderer.load(&rq(&tracks([1]), 1, Some(0)), 0, 0, true);
        drop(renderer);
    })
    .await
    .unwrap();
    // The socket goes with it (no endSession).
    let closed = &rig.fake.state.closed;
    eventually("the socket dropped", || closed.load(Ordering::SeqCst) >= 1).await;
    assert_eq!(rig.fake.count("endSession"), 0);
}

// ---- reattach ----

/// A cast left playing (*Leave it playing*): the saved queue and the cloud
/// item the device is on.
async fn left_playing(rig: &Rig, items: &[QueueItem], on: usize) -> (SavedCast, String) {
    let renderer = rig.cast(items, on, true).await;
    report(&rig.reports, is_status).await;
    let (queue_id, etag) = renderer.queue().unwrap();
    renderer.stop(true);
    wait_phase(&renderer, CastPhase::Ended(EndReason::LeftPlaying)).await;
    drop(renderer);
    let item = rig.cloud.items()[castable_media(&items[..on]).len()]
        .0
        .clone();
    (
        SavedCast {
            queue_id,
            etag: etag.map(|e| e.as_str().to_string()),
        },
        item,
    )
}

#[tokio::test]
async fn a_reattach_rejoins_and_maps_the_queue_without_a_load() {
    let rig = rig().await;
    let items = vec![track(1), local("a"), track(2), track(3)];
    let (saved, on_item) = left_playing(&rig, &items, 2).await;
    while rig.reports.try_recv().is_ok() {}
    rig.fake.state.on_start.lock().unwrap().extend([
        json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING", "progress": 42_000}),
        json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": on_item, "mediaId": "2"}}),
    ]);
    let found = reattach_to(
        target_at(&rig.fake),
        rig.client.clone(),
        Quality::Lossless,
        saved,
        Reports::Test(rig.tx.clone()),
        options(&rig.certs),
    )
    .await
    .unwrap();
    let Reattached::Rejoined {
        renderer,
        state,
        progress_ms,
    } = found
    else {
        panic!("{found:?}")
    };
    assert_eq!((state, progress_ms), (PlayerState::Playing, Some(42_000)));
    // The engine restored its queue paused on its first item, and hands it
    // over: the renderer maps it and reports where the device is.
    renderer.load(&rq(&items, 5, Some(0)), 0, 0, false);
    renderer.set_repeat(EngineRepeat::Off);
    let RenderReport::Current(item) =
        report(&rig.reports, |r| matches!(r, RenderReport::Current(_))).await
    else {
        unreachable!()
    };
    assert_eq!((item.index, item.rev), (2, 5));
    assert_eq!(
        report(&rig.reports, |r| matches!(r, RenderReport::Status { .. })).await,
        RenderReport::Status {
            playing: true,
            buffering: false,
            progress_ms: 42_000,
            duration_ms: 200_000
        }
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.fake.count("loadCloudQueue"), 1, "no new load");
    assert_eq!(rig.cloud.count("POST"), 1, "no new queue");
    assert!(
        rig.fake.count("setRepeatMode") >= 1,
        "the engine's repeat goes to the device"
    );
    // And it mirrors from there.
    let more = [items.clone(), vec![track(4)]].concat();
    renderer.queue_changed(&rq(&more, 6, Some(2)));
    mirrored(&rig, &more).await;
    let fake = &rig.fake;
    eventually("a refresh", || fake.count("refreshQueue") == 1).await;
}

#[tokio::test]
async fn a_reattach_that_does_not_rejoin_is_stopped() {
    let rig = rig().await;
    let (saved, _) = left_playing(&rig, &tracks([1, 2]), 0).await;
    rig.fake.state.joined_later.store(false, Ordering::SeqCst);
    let found = reattach_to(
        target_at(&rig.fake),
        rig.client.clone(),
        Quality::Lossless,
        saved,
        Reports::Test(rig.tx.clone()),
        options(&rig.certs),
    )
    .await
    .unwrap();
    assert!(matches!(found, Reattached::Stopped), "{found:?}");
    assert_eq!(rig.fake.last("endSession").unwrap()["stopCasting"], false);
}

#[tokio::test]
async fn a_reattach_to_a_deleted_queue_is_queue_gone() {
    let rig = rig().await;
    let (saved, _) = left_playing(&rig, &tracks([1, 2]), 0).await;
    rig.cloud.set(|s| s.queues.clear());
    let found = reattach_to(
        target_at(&rig.fake),
        rig.client.clone(),
        Quality::Lossless,
        saved,
        Reports::Test(rig.tx.clone()),
        options(&rig.certs),
    )
    .await
    .unwrap();
    assert!(matches!(found, Reattached::QueueGone), "{found:?}");
}

// ---- logs ----

#[tokio::test]
async fn a_scripted_cast_logs_no_token_user_id_session_queue_item_or_address() {
    let capture = LogCapture::with_cast_threads();
    let rig = rig().await;
    mount_token(&rig.server, Some(3_600)).await;
    let mut items = vec![track(1), local("a"), track(2), track(3)];
    let renderer = rig.cast(&items, 0, true).await;
    report(&rig.reports, is_status).await;
    items.push(track(4));
    renderer.queue_changed(&rq(&items, 2, Some(0)));
    mirrored(&rig, &items).await;
    renderer.select(&RenderItem {
        index: 2,
        rev: 2,
        track_id: TrackRef::tidal(2),
    });
    renderer.set_volume(0.25);
    renderer.pause();
    rig.fake.send(fixture("content_server_error"));
    rig.client
        .ensure_fresh(Duration::from_secs(1_000_000))
        .await
        .unwrap();
    let fake = &rig.fake;
    eventually("the script", || {
        fake.count("updateServerInfo") >= 2 && fake.count("pause") == 1
    })
    .await;
    rig.cloud.set(|s| s.stale_next_write = true);
    items.push(track(5));
    renderer.queue_changed(&rq(&items, 3, Some(0)));
    mirrored(&rig, &items).await;
    renderer.stop(false);
    wait_phase(&renderer, CastPhase::Ended(EndReason::Stopped)).await;
    drop(renderer);
    let text = capture.text();
    assert!(
        text.contains("connect: cloud queue created"),
        "the capture works: {text}"
    );
    let address = rig.fake.addr.to_string();
    for secret in [
        FAKE_TOKEN,
        FAKE_TOKEN_2,
        FAKE_USER,
        FAKE_SESSION,
        "00000000a001",
        "0000000c",
        "0000000b",
        TXT_ID,
        address.as_str(),
        "Bearer ",
    ] {
        assert!(!text.contains(secret), "{secret} in the log:\n{text}");
    }
}
