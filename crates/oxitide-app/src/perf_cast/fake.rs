//! The fake device and the fake cloud queue (`perf-cast` builds only; see `mod.rs`).
//!
//! Both listen on `127.0.0.1` and run on one small runtime of their own, so the cast's
//! own runtime and the app's are measured as they are. The device is T62's
//! [`FakeReceiver`] behind a freshly generated test CA. The cloud queue answers the
//! routes `oxitide_tidal::connect_queue` calls and keeps each queue's items and ETag:
//! `PUT` / `PATCH` / `DELETE items` are applied, a write whose `If-Match` is not the
//! queue's ETag is refused with `412` as TIDAL does, so S18's sync check compares real
//! lists. It never forwards anything anywhere.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use oxitide_audio::engine::Engine;
use oxitide_connect::testing::{Certs, FakeReceiver, FakeState, FAKE_TOKEN, FAKE_USER};
use oxitide_connect::{CastOptions, Device, DeviceId, Locator, SessionOptions, Timing};
use oxitide_tidal::auth::SessionInfo;
use oxitide_tidal::token_store::{MemoryStore, TokenSet};
use oxitide_tidal::TidalClient;
use serde_json::{json, Value};

use super::PerfCastStatus;
use crate::cast::controller::{BoxFuture, CastContext, Finder};

/// In the binary only with the feature: the `cast_fake` row carries it, and
/// `scripts/perf/perf-cast.ps1` looks for it to tell a `perf-cast` exe from a plain one.
pub const BUILD_MARKER: &str = "oxitide-perf-cast-fake-device-v1";
/// The fake device's TXT id and name.
pub const DEVICE_ID: &str = "oxitide-perf-fake-0001";
pub const DEVICE_NAME: &str = "OxiTide Perf Device";
/// The placeholder session the dummy client carries (no real session id).
const FAKE_SESSION_ID: &str = "perf-s18-session";
/// The cloud queue's routes, as `TidalClient` builds them for a non-TIDAL base.
const QUEUE_PREFIX: &str = "/connectqueue/v1/";

static ACTIVE: OnceLock<Option<PerfCast>> = OnceLock::new();

/// The fake, once per process, when `OXITIDE_PERF_SCENARIO` is `S18`.
pub(super) fn from_env() -> Option<&'static PerfCast> {
    ACTIVE
        .get_or_init(|| {
            let scenario = std::env::var(crate::perf::SCENARIO_ENV).ok();
            if !super::wanted(scenario.as_deref()) {
                return None;
            }
            match PerfCast::start(Some(std::env::temp_dir().join("oxitide-perf-s18"))) {
                Ok(fake) => {
                    tracing::info!(
                        "perf: S18's fake Connect device and cloud queue are on (loopback)"
                    );
                    crate::perf::probe(
                        "cast_fake",
                        json!({"marker": BUILD_MARKER, "device": DEVICE_NAME}),
                    );
                    Some(fake)
                }
                Err(e) => {
                    tracing::warn!("perf: S18's fake did not start: {e}");
                    None
                }
            }
        })
        .as_ref()
}

/// The fake device, the fake cloud queue and their runtime.
pub struct PerfCast {
    runtime: Option<tokio::runtime::Runtime>,
    device: FakeReceiver,
    device_state: Arc<FakeState>,
    ca: Vec<u8>,
    cloud: Arc<Cloud>,
    base: String,
    dir: PathBuf,
}

impl Drop for PerfCast {
    fn drop(&mut self) {
        // Droppable inside an async test, as the cast's own runtime is.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl PerfCast {
    /// Starts both fakes on a runtime of their own. `dir` (emptied first) holds the
    /// cast's files; `None` keeps them in a fresh folder under the system temp folder.
    pub fn start(dir: Option<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.unwrap_or_else(|| {
            std::env::temp_dir().join(format!("oxitide-perf-s18-{}", std::process::id()))
        });
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("oxitide-perf-fake")
            .enable_all()
            .build()?;
        let certs = Certs::generate();
        let cloud = Arc::new(Cloud::new(FAKE_TOKEN));
        // Started from a thread of its own, so `start` works inside an async context too.
        let handle = runtime.handle().clone();
        let app = Router::new().fallback(answer).with_state(cloud.clone());
        let (leaf, key) = (certs.leaf.clone(), certs.leaf_key.clone());
        let (device, port) = std::thread::spawn(move || {
            handle.block_on(async move {
                let device = FakeReceiver::start(&leaf, &key).await;
                let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
                let port = listener.local_addr()?.port();
                tokio::spawn(async move {
                    if let Err(e) = axum::serve(listener, app).await {
                        tracing::warn!("perf: the fake cloud queue stopped: {e}");
                    }
                });
                Ok::<_, std::io::Error>((device, port))
            })
        })
        .join()
        .map_err(|_| std::io::Error::other("the fake's start panicked"))??;
        Ok(Self {
            runtime: Some(runtime),
            device_state: device.state.clone(),
            device,
            ca: certs.ca,
            cloud,
            base: format!("http://127.0.0.1:{port}"),
            dir,
        })
    }

    /// The cast's browse: the fake device for its id, nothing else, no multicast.
    pub fn finder(&self) -> Arc<dyn Finder> {
        Arc::new(LoopbackFinder(self.device.addr))
    }

    /// The app's cast options with the test CA trusted, and no browse after a lost socket.
    pub fn options(&self) -> CastOptions {
        CastOptions {
            session: SessionOptions::trusting_test_ca(Timing::default(), &self.ca),
            locator: Locator::new(|_, _| Box::pin(async { None })),
            ..CastOptions::default()
        }
    }

    /// Where the cast's `cast.json`, known devices and log go during the run.
    pub fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    /// A cast command's context in S18: the dummy client and devices on, whatever the
    /// account and the setting are.
    pub fn apply(&self, ctx: &mut CastContext) {
        ctx.client = Some(self.client());
        ctx.show_devices = true;
    }

    /// A client for the fake cloud queue with placeholder credentials. Its token
    /// expires in a day, so no refresh is due; one would go to the fake too.
    pub fn client(&self) -> TidalClient {
        let http = oxitide_tidal::build_client(|builder| {
            builder
                .no_proxy()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(30))
        });
        TidalClient::new(
            http,
            self.base.clone(),
            format!("{}/token", self.base),
            SessionInfo {
                session_id: FAKE_SESSION_ID.into(),
                country_code: "US".into(),
                user_id: FAKE_USER.parse().expect("a numeric placeholder"),
            },
            TokenSet {
                access_token: FAKE_TOKEN.into(),
                refresh_token: Some("perf-s18-refresh".into()),
                token_type: "Bearer".into(),
                expires_at: Some(now_unix_ms() as i64 / 1000 + 24 * 3600),
            },
            Arc::new(MemoryStore::default()),
        )
    }

    /// What the fakes have seen, against `engine`'s queue.
    pub fn status(&self, engine: Option<&Engine>) -> PerfCastStatus {
        let engine_media: Vec<String> = engine
            .map(|engine| {
                engine
                    .state()
                    .queue
                    .iter()
                    .filter_map(|item| item.track_id.tidal_id())
                    .map(|id| id.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let s = self.cloud.state.lock().unwrap();
        let queue = s.current.as_ref().and_then(|id| s.queues.get(id));
        let in_sync = queue.is_some_and(|q| {
            q.items.len() == engine_media.len()
                && q.items.iter().zip(&engine_media).all(|((_, m), e)| m == e)
        });
        PerfCastStatus {
            device_id: DEVICE_ID.into(),
            device_name: DEVICE_NAME.into(),
            requests: s.requests,
            device_commands: self.device_state.received.lock().unwrap().len() as u64,
            queue_len: queue.map(|q| q.items.len()),
            engine_len: engine_media.len(),
            in_sync,
            last_write_unix_ms: s.last_write,
            deletes: s.deletes,
            foreign_auth: s.foreign_auth,
            unexpected: s.unexpected,
            stale: s.stale,
        }
    }

    /// The commands the device received, by name.
    #[cfg(test)]
    pub fn device_commands(&self) -> Vec<Value> {
        self.device_state.received.lock().unwrap().clone()
    }

    /// TCP connections the device accepted.
    #[cfg(test)]
    pub fn device_connections(&self) -> usize {
        self.device_state
            .tcp_accepted
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Answers a browse for the fake device's id with its loopback address.
struct LoopbackFinder(SocketAddrV4);

impl Finder for LoopbackFinder {
    fn find(&self, ids: Vec<DeviceId>, _timeout: Duration) -> BoxFuture<Vec<Device>> {
        let id = DeviceId::new(DEVICE_ID);
        let found = ids.contains(&id).then(|| Device {
            id,
            name: DEVICE_NAME.into(),
            model: Some("OxiTide perf fake".into()),
            version: None,
            addrs: vec![*self.0.ip()],
            port: self.0.port(),
        });
        Box::pin(async move { found.into_iter().collect() })
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---- the cloud queue ----

struct Queue {
    /// (item id, media id), in order.
    items: Vec<(String, String)>,
    etag: u64,
}

#[derive(Default)]
struct CloudState {
    queues: HashMap<String, Queue>,
    /// The last queue created (the cast's).
    current: Option<String>,
    next_id: u64,
    requests: u64,
    deletes: u64,
    foreign_auth: u64,
    unexpected: u64,
    stale: u64,
    last_write: Option<u64>,
}

struct Cloud {
    bearer: String,
    state: Mutex<CloudState>,
}

impl Cloud {
    fn new(token: &str) -> Self {
        Self {
            bearer: format!("Bearer {token}"),
            state: Mutex::new(CloudState::default()),
        }
    }
}

impl CloudState {
    fn id(&mut self, kind: u32) -> String {
        self.next_id += 1;
        format!("00000000-0000-4000-8000-{kind:04x}{:08x}", self.next_id)
    }

    /// New items from a request body's `items`, with fresh ids.
    fn new_items(&mut self, body: &Value) -> Option<Vec<(String, String)>> {
        let mut out = Vec::new();
        for item in body["items"].as_array()? {
            let media = item["media_id"].as_str()?.to_string();
            out.push((self.id(0xb), media));
        }
        Some(out)
    }
}

fn etag(n: u64) -> String {
    format!("\"e{n}\"")
}

fn item_json((id, media): &(String, String)) -> Value {
    json!({"id": id, "media_id": media, "type": "track", "properties": {"active": "false"}})
}

fn reply(status: StatusCode, tag: Option<u64>, body: Option<Value>) -> Response {
    let mut response = match body {
        Some(body) => (
            status,
            [(header::CONTENT_TYPE, "application/json")],
            body.to_string(),
        )
            .into_response(),
        None => status.into_response(),
    };
    if let Some(tag) = tag {
        if let Ok(value) = etag(tag).parse() {
            response.headers_mut().insert(header::ETAG, value);
        }
    }
    response
}

/// A queue or item that is not there, as TIDAL words it (`_not_found` in the body).
fn gone(what: &str) -> Response {
    reply(
        StatusCode::NOT_FOUND,
        None,
        Some(json!({"status": 404, "userMessage": format!("{what}_not_found")})),
    )
}

fn query_value(uri: &Uri, key: &str) -> Option<u64> {
    uri.query()?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| v.parse().ok()).flatten()
    })
}

async fn answer(
    State(cloud): State<Arc<Cloud>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let mut s = cloud.state.lock().unwrap();
    s.requests += 1;
    let path = uri.path().to_string();
    if method == Method::POST && path == "/token" {
        // Never due in a run; a refresh gets another placeholder.
        return reply(
            StatusCode::OK,
            None,
            Some(
                json!({"access_token": cloud.bearer.trim_start_matches("Bearer "),
                "refresh_token": "perf-s18-refresh", "token_type": "Bearer", "expires_in": 86_400}),
            ),
        );
    }
    let Some(rest) = path.strip_prefix(QUEUE_PREFIX) else {
        s.unexpected += 1;
        return reply(StatusCode::NOT_FOUND, None, None);
    };
    let authorized = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == cloud.bearer);
    if !authorized {
        s.foreign_auth += 1;
        return reply(StatusCode::UNAUTHORIZED, None, None);
    }
    let parts: Vec<String> = rest.split('/').map(str::to_string).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    match (method.as_str(), parts.as_slice()) {
        ("POST", ["queues"]) => {
            let Some(items) = s.new_items(&body) else {
                return reply(StatusCode::BAD_REQUEST, None, None);
            };
            let id = s.id(0xc);
            let listed: Vec<Value> = items.iter().map(item_json).collect();
            s.queues.insert(id.clone(), Queue { items, etag: 1 });
            s.current = Some(id.clone());
            s.last_write = Some(now_unix_ms());
            reply(
                StatusCode::CREATED,
                Some(1),
                Some(json!({"id": id, "items": listed, "repeat_mode": "off", "shuffled": false})),
            )
        }
        ("GET", ["queues", id]) => match s.queues.get(*id) {
            Some(q) => {
                let listed: Vec<Value> = q.items.iter().map(item_json).collect();
                reply(
                    StatusCode::OK,
                    Some(q.etag),
                    Some(
                        json!({"id": id, "items": listed, "repeat_mode": "off", "shuffled": false}),
                    ),
                )
            }
            None => gone("queue"),
        },
        ("GET", ["queues", id, "items"]) => match s.queues.get(*id) {
            Some(q) => {
                let offset = query_value(&uri, "offset").unwrap_or(0) as usize;
                let limit = query_value(&uri, "limit").unwrap_or(100) as usize;
                let listed: Vec<Value> = q
                    .items
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(item_json)
                    .collect();
                reply(
                    StatusCode::OK,
                    Some(q.etag),
                    Some(json!({"items": listed, "total": q.items.len(), "offset": offset})),
                )
            }
            None => gone("queue"),
        },
        (verb @ ("PUT" | "PATCH" | "DELETE"), ["queues", id, ..]) => {
            let id = id.to_string();
            let Some(current) = s.queues.get(&id).map(|q| q.etag) else {
                return gone("queue");
            };
            if if_match.as_deref() != Some(etag(current).as_str()) {
                s.stale += 1;
                return reply(StatusCode::PRECONDITION_FAILED, None, None);
            }
            let tail: Vec<&str> = parts[2..].to_vec();
            let result = match (verb, tail.as_slice()) {
                ("PUT", ["items"]) => insert(&mut s, &id, &body),
                ("PATCH", ["items"]) => move_items(&mut s, &id, &body),
                ("DELETE", ["items", uid]) => remove(&mut s, &id, uid),
                ("DELETE", []) => {
                    s.queues.remove(&id);
                    s.deletes += 1;
                    return reply(StatusCode::NO_CONTENT, None, None);
                }
                _ => {
                    s.unexpected += 1;
                    return reply(StatusCode::NOT_FOUND, None, None);
                }
            };
            match result {
                Ok(listed) => {
                    let q = s.queues.get_mut(&id).expect("checked above");
                    q.etag += 1;
                    let tag = q.etag;
                    s.last_write = Some(now_unix_ms());
                    reply(StatusCode::OK, Some(tag), Some(json!({"items": listed})))
                }
                Err(Refused::BadRequest) => reply(StatusCode::BAD_REQUEST, None, None),
                Err(Refused::ItemGone) => gone("item"),
            }
        }
        _ => {
            s.unexpected += 1;
            reply(StatusCode::NOT_FOUND, None, None)
        }
    }
}

/// Why an item write was refused (answered by the caller).
enum Refused {
    BadRequest,
    ItemGone,
}

/// `PUT items {items, mode, item_id?}`: after (`append`) or before (`prepend`) the
/// anchor, else at the end or the start.
fn insert(s: &mut CloudState, id: &str, body: &Value) -> Result<Vec<Value>, Refused> {
    let new = s.new_items(body).ok_or(Refused::BadRequest)?;
    let prepend = body["mode"] == "prepend";
    let q = s.queues.get_mut(id).expect("checked by the caller");
    let at = match body["item_id"].as_str() {
        Some(anchor) => {
            let found = q
                .items
                .iter()
                .position(|(i, _)| i == anchor)
                .ok_or(Refused::ItemGone)?;
            if prepend {
                found
            } else {
                found + 1
            }
        }
        None if prepend => 0,
        None => q.items.len(),
    };
    let listed = new.iter().map(item_json).collect();
    q.items.splice(at..at, new);
    Ok(listed)
}

/// `PATCH items {after, ids}`: the items `ids` move, in that order, after `after` (the
/// front when null).
fn move_items(s: &mut CloudState, id: &str, body: &Value) -> Result<Vec<Value>, Refused> {
    let ids: Vec<&str> = body["ids"]
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let after = body["after"].as_str();
    let q = s.queues.get_mut(id).expect("checked by the caller");
    // Checked before anything moves, so a refused move changes nothing.
    let known = |uid: &str| q.items.iter().any(|(i, _)| i == uid);
    if !ids.iter().all(|uid| known(uid)) || after.is_some_and(|a| !known(a) || ids.contains(&a)) {
        return Err(Refused::ItemGone);
    }
    let mut taken: Vec<(String, String)> = Vec::with_capacity(ids.len());
    for uid in &ids {
        let at = q.items.iter().position(|(i, _)| i == uid).expect("checked");
        taken.push(q.items.remove(at));
    }
    let at = match after {
        Some(after) => {
            q.items
                .iter()
                .position(|(i, _)| i == after)
                .expect("checked")
                + 1
        }
        None => 0,
    };
    q.items.splice(at..at, taken);
    Ok(Vec::new())
}

/// `DELETE items/{uid}`.
fn remove(s: &mut CloudState, id: &str, uid: &str) -> Result<Vec<Value>, Refused> {
    let q = s.queues.get_mut(id).expect("checked by the caller");
    let at = q
        .items
        .iter()
        .position(|(i, _)| i == uid)
        .ok_or(Refused::ItemGone)?;
    q.items.remove(at);
    Ok(Vec::new())
}

#[cfg(test)]
mod tests;
