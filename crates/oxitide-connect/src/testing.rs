//! Test support: generated certificates, the recorded device messages, a
//! fake receiver on `127.0.0.1` and a log capture. Nothing here is built
//! outside tests: this crate's own, or other crates' through the
//! `test-support` feature (a dev-dependency feature; the log capture stays
//! this crate's), and the app's off-by-default `perf-cast` measurement build
//! (perf scenario S18). No real id or token appears.

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

/// Placeholders, shaped like the real values (a JWT-like token, a numeric
/// user id) so a leak check means something.
pub const FAKE_TOKEN: &str = "eyJmYWtlIjoidG9rZW4ifQ.eyJub3QiOiJyZWFsIn0.ZmFrZS1zaWduYXR1cmUtb25l";
pub const FAKE_TOKEN_2: &str =
    "eyJmYWtlIjoidG9rZW4ifQ.eyJyZW5ld2VkIjp0cnVlfQ.ZmFrZS1zaWduYXR1cmUtdHdv";
pub const FAKE_USER: &str = "987654321";
pub const FAKE_SESSION: &str = "00000000-0000-4000-8000-00000000a001";
pub const FAKE_QUEUE: &str = "00000000-0000-4000-8000-0000000c0001";

const FIXTURES: &str = include_str!("../fixtures/device_messages.json");

fn fixture_map() -> serde_json::Map<String, Value> {
    match serde_json::from_str::<Value>(FIXTURES).expect("fixtures parse") {
        Value::Object(map) => map,
        _ => panic!("fixtures are an object"),
    }
}

/// One recorded message as the device sends it (JSON text).
pub fn fixture(name: &str) -> String {
    fixture_map()
        .get(name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .to_string()
}

/// Every recorded message.
pub fn fixtures() -> Vec<String> {
    fixture_map()
        .into_iter()
        .filter(|(k, _)| !k.starts_with('_'))
        .map(|(_, v)| v.to_string())
        .collect()
}

/// A test CA and leaves, freshly generated (ECDSA P-256).
pub struct Certs {
    /// The test CA's certificate (DER), the anchor a test session trusts.
    pub ca: Vec<u8>,
    /// Issued by the CA, serverAuth, with no CN and no subjectAltName (as a
    /// TIDAL receiver's leaf).
    pub leaf: CertificateDer<'static>,
    pub leaf_key: Vec<u8>,
    /// Issued by the CA, clientAuth only.
    pub client_only_leaf: CertificateDer<'static>,
    pub client_only_key: Vec<u8>,
    /// Issued by another CA.
    pub rogue_leaf: CertificateDer<'static>,
    pub rogue_key: Vec<u8>,
}

impl Certs {
    pub fn generate() -> Self {
        use rcgen::{
            BasicConstraints, CertificateParams, DistinguishedName, DnType,
            ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
        };
        let window = |p: &mut CertificateParams| {
            p.not_before = rcgen::date_time_ymd(2020, 1, 1);
            p.not_after = rcgen::date_time_ymd(2100, 1, 1);
        };
        let ca = |name: &str| {
            let key = KeyPair::generate().unwrap();
            let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
            p.distinguished_name = DistinguishedName::new();
            p.distinguished_name.push(DnType::CommonName, name);
            p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
            p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            window(&mut p);
            let cert = p.self_signed(&key).unwrap();
            (cert, Issuer::new(p, key))
        };
        let leaf = |issuer: &Issuer<'_, KeyPair>, usage: ExtendedKeyUsagePurpose| {
            let key = KeyPair::generate().unwrap();
            let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
            p.distinguished_name = DistinguishedName::new();
            p.extended_key_usages = vec![usage];
            p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
            window(&mut p);
            let cert = p.signed_by(&key, issuer).unwrap();
            (cert.der().clone(), key.serialize_der())
        };
        let (ca_cert, ca_issuer) = ca("OxiTide Test Connect CA");
        let (_, rogue_issuer) = ca("Not TIDAL");
        let (leaf_cert, leaf_key) = leaf(&ca_issuer, ExtendedKeyUsagePurpose::ServerAuth);
        let (client_cert, client_key) = leaf(&ca_issuer, ExtendedKeyUsagePurpose::ClientAuth);
        let (rogue_cert, rogue_key) = leaf(&rogue_issuer, ExtendedKeyUsagePurpose::ServerAuth);
        Self {
            ca: ca_cert.der().to_vec(),
            leaf: leaf_cert,
            leaf_key,
            client_only_leaf: client_cert,
            client_only_key: client_key,
            rogue_leaf: rogue_cert,
            rogue_key,
        }
    }
}

/// Control of the fake's current connection.
enum Ctl {
    Send(String),
    /// Drop the TCP connection with no WebSocket close and no
    /// `notifySessionEnded`.
    Drop,
    /// Stop reading: pings go unanswered.
    Stall,
    /// A deferred `loadCloudQueue` / `refreshQueue` is done: the device now
    /// holds `items` (cloud item ids) and answers `msg`.
    Synced {
        msg: Value,
        items: Vec<String>,
    },
}

/// The cloud items of a queue (by queue id), as the device would read them.
pub type CloudLookup = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// As the bench receiver (2026-12-01): the device holds its own copy of the
/// cloud queue, which it reads `delay` after a `loadCloudQueue` or a
/// `refreshQueue` arrives (it answers then), and refuses with `1003` a
/// `selectQueueItem` that names an item its copy does not have, and a
/// `refreshQueue` whose read lacks the item it plays (its copy unchanged).
pub struct QueueModel {
    pub lookup: CloudLookup,
    pub delay: std::time::Duration,
    /// After such a refusal the next load or refresh gets no
    /// `notifyRequestResult`, though the device still takes the queue and
    /// says so (`notifyQueueChanged`, `notifyMediaChanged`).
    pub silent_after_refusal: bool,
}

/// The code the bench receiver refuses a select of an unknown item with.
pub const UNKNOWN_ITEM: i64 = 1003;

/// What the fake saw, and how it behaves.
#[derive(Default)]
pub struct FakeState {
    /// Every text message received, parsed, in order.
    pub received: Mutex<Vec<Value>>,
    pub tcp_accepted: AtomicUsize,
    pub tls_failures: AtomicUsize,
    pub upgrades: AtomicUsize,
    /// Connections whose task ended (socket dropped or closed).
    pub closed: AtomicUsize,
    /// Accept TCP, then drop it at once (a device gone from the address).
    pub refuse: AtomicBool,
    /// `joined` in `notifySessionStarted` on the first connection; later
    /// connections answer `joined_later`.
    pub joined_first: AtomicBool,
    pub joined_later: AtomicBool,
    /// `resultCode` per command (default 0).
    pub codes: Mutex<HashMap<String, i64>>,
    /// Commands that get no `notifyRequestResult`.
    pub silent: Mutex<HashSet<String>>,
    /// Commands that get no answer at all (no result, no notice).
    pub ignored: Mutex<HashSet<String>>,
    /// As the WiiM (probe 2, P3): `setVolume` / `setMute` are applied but
    /// not reported back.
    pub no_volume_echo: AtomicBool,
    /// As the bench receiver: a load with `autoplay` stays PAUSED until an
    /// explicit `play`.
    pub no_autoplay: AtomicBool,
    /// Whatever follows a load's result (its queue, media and status
    /// notices, then anything else) comes this long after it, in order: a
    /// socket that holds small writes back (this fake's own did on Linux).
    pub load_notice_delay: Mutex<Option<std::time::Duration>>,
    /// Sent after every `notifySessionStarted` (a rejoining device telling
    /// its state).
    pub on_start: Mutex<Vec<Value>>,
    /// The device's own copy of the queue (off by default: every select is
    /// taken).
    pub queue_model: Mutex<Option<QueueModel>>,
    /// The items the device holds, under `queue_model`.
    held: Mutex<HashSet<String>>,
    /// The next load or refresh goes unanswered (`silent_after_refusal`).
    mute_next_sync: AtomicBool,
    /// Selects refused with [`UNKNOWN_ITEM`].
    pub refused_selects: AtomicUsize,
    /// Refreshes refused with [`UNKNOWN_ITEM`] (the read lacked the item
    /// the device plays).
    pub refused_refreshes: AtomicUsize,
    /// The cloud item the device plays (its last load's or select's).
    playing: Mutex<Option<String>>,
    ctl: Mutex<Option<mpsc::UnboundedSender<Ctl>>>,
    acceptor: Mutex<Option<TlsAcceptor>>,
}

fn acceptor(cert: &CertificateDer<'static>, key: &[u8]) -> TlsAcceptor {
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
    )
    .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

/// A TIDAL Connect receiver on `127.0.0.1`, speaking §4's messages from the
/// recorded shapes.
pub struct FakeReceiver {
    pub addr: SocketAddrV4,
    pub state: Arc<FakeState>,
    task: JoinHandle<()>,
}

impl Drop for FakeReceiver {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeReceiver {
    /// Serves `cert` / `key` (PKCS#8 DER).
    pub async fn start(cert: &CertificateDer<'static>, key: &[u8]) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = match listener.local_addr().unwrap() {
            std::net::SocketAddr::V4(a) => a,
            other => panic!("{other}"),
        };
        let state = Arc::new(FakeState {
            joined_later: AtomicBool::new(true),
            acceptor: Mutex::new(Some(acceptor(cert, key))),
            ..FakeState::default()
        });
        let shared = state.clone();
        let task = tokio::spawn(async move {
            let mut index = 0usize;
            while let Ok((tcp, _)) = listener.accept().await {
                shared.tcp_accepted.fetch_add(1, Ordering::SeqCst);
                if shared.refuse.load(Ordering::SeqCst) {
                    drop(tcp);
                    continue;
                }
                let first = index == 0;
                index += 1;
                let acceptor = shared.acceptor.lock().unwrap().clone().unwrap();
                tokio::spawn(serve(tcp, acceptor, shared.clone(), first));
            }
        });
        Self { addr, state, task }
    }

    /// Serves another certificate from the next connection on.
    pub fn swap_cert(&self, cert: &CertificateDer<'static>, key: &[u8]) {
        *self.state.acceptor.lock().unwrap() = Some(acceptor(cert, key));
    }

    fn ctl(&self, ctl: Ctl) {
        if let Some(tx) = self.state.ctl.lock().unwrap().as_ref() {
            let _ = tx.send(ctl);
        }
    }

    /// Sends raw text on the current connection.
    pub fn send(&self, text: impl Into<String>) {
        self.ctl(Ctl::Send(text.into()));
    }

    pub fn drop_connection(&self) {
        self.ctl(Ctl::Drop);
    }

    pub fn stall(&self) {
        self.ctl(Ctl::Stall);
    }

    pub fn set_code(&self, command: &str, code: i64) {
        self.state
            .codes
            .lock()
            .unwrap()
            .insert(command.into(), code);
    }

    pub fn set_silent(&self, command: &str) {
        self.state.silent.lock().unwrap().insert(command.into());
    }

    /// `command` gets no answer at all from now on.
    pub fn ignore(&self, command: &str) {
        self.state.ignored.lock().unwrap().insert(command.into());
    }

    /// The device keeps its own copy of the queue from now on
    /// ([`QueueModel`]), starting with `held` (the items it has now).
    pub fn model_queue(&self, model: QueueModel, held: Vec<String>) {
        *self.state.held.lock().unwrap() = held.into_iter().collect();
        *self.state.queue_model.lock().unwrap() = Some(model);
    }

    /// The device moved to cloud item `item` without telling (a notice lost).
    pub fn set_playing(&self, item: &str) {
        *self.state.playing.lock().unwrap() = Some(item.into());
    }

    /// The commands received so far, by name.
    pub fn commands(&self) -> Vec<String> {
        self.state
            .received
            .lock()
            .unwrap()
            .iter()
            .map(|m| m["command"].as_str().unwrap_or("").to_string())
            .collect()
    }

    /// The last message received for `command`.
    pub fn last(&self, command: &str) -> Option<Value> {
        self.state
            .received
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["command"] == command)
            .cloned()
    }

    pub fn count(&self, command: &str) -> usize {
        self.commands().iter().filter(|c| *c == command).count()
    }
}

fn status(state: &str, progress: u64) -> Value {
    json!({"command": "notifyPlayerStatusChanged", "playerState": state, "progress": progress})
}

/// What the fake answers to one command, in order.
fn answer(state: &FakeState, msg: &Value, first: bool) -> Vec<Value> {
    let command = msg["command"].as_str().unwrap_or("");
    let mut out = Vec::new();
    if state.ignored.lock().unwrap().contains(command) {
        return out;
    }
    match command {
        "startSession" => {
            let joined = if first {
                state.joined_first.load(Ordering::SeqCst)
            } else {
                state.joined_later.load(Ordering::SeqCst)
            };
            out.push(json!({"command": "notifySessionStarted", "sessionId": FAKE_SESSION, "joined": joined}));
            out.extend(state.on_start.lock().unwrap().iter().cloned());
            return out;
        }
        "endSession" => {
            if !state.silent.lock().unwrap().contains(command) {
                out.push(json!({"command": "notifySessionEnded", "sessionId": FAKE_SESSION, "suspended": false}));
            }
            return out;
        }
        _ => {}
    }
    if let Some(id) = msg.get("requestId") {
        if !state.silent.lock().unwrap().contains(command) {
            let code = state
                .codes
                .lock()
                .unwrap()
                .get(command)
                .copied()
                .unwrap_or(0);
            out.push(
                json!({"command": "notifyRequestResult", "requestId": id, "resultCode": code}),
            );
        }
    }
    match command {
        "loadCloudQueue" => {
            let queue = &msg["queueInfo"];
            out.push(json!({"command": "notifyQueueChanged", "queueInfo": {
                "queueId": queue["queueId"], "repeatMode": queue["repeatMode"], "shuffled": false,
                "maxAfterSize": 10, "maxBeforeSize": 10}}));
            out.push(
                json!({"command": "notifyMediaChanged", "mediaInfo": msg["currentMediaInfo"]}),
            );
            out.push(status("BUFFERING", msg["position"].as_u64().unwrap_or(0)));
            if msg["autoplay"] == true && !state.no_autoplay.load(Ordering::SeqCst) {
                out.push(status("PLAYING", msg["position"].as_u64().unwrap_or(0)));
            } else {
                out.push(status("PAUSED", msg["position"].as_u64().unwrap_or(0)));
            }
        }
        "play" => out.push(status("PLAYING", 1_000)),
        "pause" => out.push(status("PAUSED", 1_000)),
        "seek" => out.push(status("PLAYING", msg["position"].as_u64().unwrap_or(0))),
        "selectQueueItem" => {
            out.push(json!({"command": "notifyMediaChanged", "mediaInfo": msg["mediaInfo"]}));
            out.push(status("PLAYING", 0));
        }
        "setVolume" | "setMute" if state.no_volume_echo.load(Ordering::SeqCst) => {}
        "setVolume" => out.push(json!({"command": "notifyDeviceStatusChanged",
            "volume": {"level": msg["level"], "mute": false}})),
        "setMute" => out.push(json!({"command": "notifyDeviceStatusChanged",
            "volume": {"level": 0.2, "mute": msg["mute"]}})),
        "setRepeatMode" => out.push(json!({"command": "notifyQueueChanged",
            "queueInfo": {"queueId": FAKE_QUEUE, "repeatMode": msg["repeatMode"]}})),
        "refreshQueue" => out.push(json!({"command": "notifyQueueItemsChanged",
            "queueInfo": {"queueId": msg["queueId"]}})),
        _ => {}
    }
    out
}

/// Under a [`QueueModel`]: a load or refresh is answered once its delay has
/// passed (`Ctl::Synced`), and a select of an item the device's copy does not
/// have is refused. `None`: answer as usual.
fn modelled(state: &Arc<FakeState>, msg: &Value) -> Option<Vec<Value>> {
    let model = state.queue_model.lock().unwrap();
    let model = model.as_ref()?;
    match msg["command"].as_str().unwrap_or("") {
        "loadCloudQueue" | "refreshQueue" => {
            let queue_id = msg["queueInfo"]["queueId"]
                .as_str()
                .or_else(|| msg["queueId"].as_str())
                .unwrap_or("")
                .to_string();
            let lookup = model.lookup.clone();
            let delay = model.delay;
            let ctl = state.ctl.lock().unwrap().clone()?;
            let msg = msg.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let items = lookup(&queue_id);
                let _ = ctl.send(Ctl::Synced { msg, items });
            });
            Some(Vec::new())
        }
        "selectQueueItem" => {
            let item = msg["mediaInfo"]["itemId"].as_str().unwrap_or("");
            if state.held.lock().unwrap().contains(item) {
                return None;
            }
            state.refused_selects.fetch_add(1, Ordering::SeqCst);
            if model.silent_after_refusal {
                state.mute_next_sync.store(true, Ordering::SeqCst);
            }
            Some(vec![json!({"command": "notifyRequestResult",
                "requestId": msg["requestId"], "resultCode": UNKNOWN_ITEM})])
        }
        _ => None,
    }
}

/// The fake's sending side: at once, or, while held, queued in order until
/// the hold ends (a socket that holds small writes back).
struct Out {
    ws: WebSocketStream<tokio_rustls::server::TlsStream<TcpStream>>,
    held: Option<(tokio::time::Instant, Vec<String>)>,
}

impl Out {
    /// `false` once the socket is gone.
    async fn send(&mut self, text: String) -> bool {
        match &mut self.held {
            Some((_, queue)) => {
                queue.push(text);
                true
            }
            None => self.ws.send(Message::text(text)).await.is_ok(),
        }
    }

    fn hold_for(&mut self, delay: std::time::Duration) {
        if self.held.is_none() {
            self.held = Some((tokio::time::Instant::now() + delay, Vec::new()));
        }
    }

    async fn release(&mut self) -> bool {
        for text in self.held.take().map(|(_, queue)| queue).unwrap_or_default() {
            if self.ws.send(Message::text(text)).await.is_err() {
                return false;
            }
        }
        true
    }
}

async fn serve(tcp: TcpStream, acceptor: TlsAcceptor, state: Arc<FakeState>, first: bool) {
    let tls = match acceptor.accept(tcp).await {
        Ok(tls) => tls,
        Err(_) => {
            state.tls_failures.fetch_add(1, Ordering::SeqCst);
            state.closed.fetch_add(1, Ordering::SeqCst);
            return;
        }
    };
    let Ok(ws) = tokio_tungstenite::accept_async(tls).await else {
        state.closed.fetch_add(1, Ordering::SeqCst);
        return;
    };
    state.upgrades.fetch_add(1, Ordering::SeqCst);
    let (tx, mut rx) = mpsc::unbounded_channel();
    *state.ctl.lock().unwrap() = Some(tx);
    let mut stalled = false;
    let mut out = Out { ws, held: None };
    loop {
        let release_at = out.held.as_ref().map(|(at, _)| *at);
        tokio::select! {
            _ = tokio::time::sleep_until(release_at.unwrap_or_else(tokio::time::Instant::now)),
                if release_at.is_some() => {
                if !out.release().await {
                    break;
                }
            }
            ctl = rx.recv() => match ctl {
                None | Some(Ctl::Drop) => break,
                Some(Ctl::Stall) => stalled = true,
                Some(Ctl::Send(text)) => {
                    if !out.send(text).await {
                        break;
                    }
                }
                Some(Ctl::Synced { msg, items }) => {
                    let playing = state.playing.lock().unwrap().clone();
                    let lost = msg["command"] == "refreshQueue"
                        && playing.is_some_and(|p| !items.contains(&p));
                    if lost {
                        state.refused_refreshes.fetch_add(1, Ordering::SeqCst);
                        let refusal = json!({"command": "notifyRequestResult",
                            "requestId": msg["requestId"], "resultCode": UNKNOWN_ITEM});
                        if !out.send(refusal.to_string()).await {
                            break;
                        }
                        continue;
                    }
                    *state.held.lock().unwrap() = items.into_iter().collect();
                    let mute = state.mute_next_sync.swap(false, Ordering::SeqCst);
                    for reply in answer(&state, &msg, first) {
                        if mute && reply["command"] == "notifyRequestResult" {
                            continue;
                        }
                        if !out.send(reply.to_string()).await {
                            break;
                        }
                    }
                }
            },
            frame = out.ws.next(), if !stalled => match frame {
                Some(Ok(Message::Text(text))) => {
                    let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                    state.received.lock().unwrap().push(msg.clone());
                    // A silent end leaves the socket open and goes quiet:
                    // no confirmation, no close, no more pongs.
                    let silent_end = msg["command"] == "endSession"
                        && state.silent.lock().unwrap().contains("endSession");
                    stalled = silent_end;
                    let ending = msg["command"] == "endSession" && !silent_end;
                    let replies = match modelled(&state, &msg) {
                        Some(replies) => replies,
                        None => answer(&state, &msg, first),
                    };
                    // Everything after a load's result waits (in order).
                    let notice_delay = *state.load_notice_delay.lock().unwrap();
                    let notice_delay = notice_delay.filter(|_| msg["command"] == "loadCloudQueue");
                    // What it plays now: a load's item, or a select's it took.
                    let refused = replies.iter().any(|r| r["resultCode"] == UNKNOWN_ITEM);
                    let playing = match msg["command"].as_str() {
                        Some("loadCloudQueue") => msg["currentMediaInfo"]["itemId"].as_str(),
                        Some("selectQueueItem") if !refused => msg["mediaInfo"]["itemId"].as_str(),
                        _ => None,
                    };
                    if let Some(item) = playing {
                        *state.playing.lock().unwrap() = Some(item.to_string());
                    }
                    for reply in replies {
                        let result = reply["command"] == "notifyRequestResult";
                        if !out.send(reply.to_string()).await {
                            break;
                        }
                        if let Some(delay) = notice_delay.filter(|_| result) {
                            out.hold_for(delay);
                        }
                    }
                    if ending {
                        let _ = out.release().await;
                        let _ = out.ws.close(None).await;
                        break;
                    }
                }
                Some(Ok(_)) => {}
                None | Some(Err(_)) => break,
            },
        }
    }
    state.closed.fetch_add(1, Ordering::SeqCst);
}

/// Everything logged on the current thread while it lives: this crate's
/// events at TRACE, and dependencies' `log` records (tungstenite) at DEBUG,
/// the most an app log is expected to show of them. Use it on a
/// current-thread runtime, so the session's tasks log on the test thread.
/// [`LogCapture::with_cast_threads`] also takes what the casts' own
/// runtimes (`oxitide-cast` threads) log while it lives.
///
/// One global subscriber writes to the capturing thread's buffer only. A
/// thread-local default would race the other tests over tracing's cached
/// per-callsite interest and lose events.
#[cfg(test)]
pub struct LogCapture {
    buffer: Arc<Mutex<Vec<u8>>>,
    cast_threads: bool,
}

#[cfg(test)]
thread_local! {
    static CAPTURE: std::cell::RefCell<Option<Arc<Mutex<Vec<u8>>>>> =
        const { std::cell::RefCell::new(None) };
}

/// The buffer `oxitide-cast` threads write to (one capture at a time; other
/// tests' casts may add to it, which only makes a leak check stricter).
#[cfg(test)]
static CAST_CAPTURE: Mutex<Option<Arc<Mutex<Vec<u8>>>>> = Mutex::new(None);

#[cfg(test)]
impl LogCapture {
    pub fn start() -> Self {
        use tracing_subscriber::layer::SubscriberExt;
        static GLOBAL: OnceLock<()> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            let _ = tracing_log::LogTracer::builder()
                .with_max_level(tracing_log::log::LevelFilter::Debug)
                .init();
            let subscriber = tracing_subscriber::registry()
                .with(
                    tracing_subscriber::filter::Targets::new()
                        .with_default(tracing::Level::TRACE)
                        .with_target("tungstenite", tracing::Level::DEBUG)
                        .with_target("tokio_tungstenite", tracing::Level::DEBUG),
                )
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_ansi(false)
                        .with_writer(|| ThreadWriter),
                );
            tracing::subscriber::set_global_default(subscriber).expect("one global subscriber");
        });
        tracing::callsite::rebuild_interest_cache();
        let buffer = Arc::new(Mutex::new(Vec::new()));
        CAPTURE.with(|c| *c.borrow_mut() = Some(buffer.clone()));
        Self {
            buffer,
            cast_threads: false,
        }
    }

    pub fn with_cast_threads() -> Self {
        let mut capture = Self::start();
        *CAST_CAPTURE.lock().unwrap() = Some(capture.buffer.clone());
        capture.cast_threads = true;
        capture
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.buffer.lock().unwrap()).into_owned()
    }
}

#[cfg(test)]
impl Drop for LogCapture {
    fn drop(&mut self) {
        CAPTURE.with(|c| *c.borrow_mut() = None);
        if self.cast_threads {
            *CAST_CAPTURE.lock().unwrap() = None;
        }
    }
}

/// Writes to the current thread's capture buffer (or, on a cast runtime's
/// thread, to the cast capture), or nowhere.
#[cfg(test)]
struct ThreadWriter;

#[cfg(test)]
impl Write for ThreadWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = CAPTURE.with(|c| match c.borrow().as_ref() {
            Some(buffer) => {
                buffer.lock().unwrap().extend_from_slice(buf);
                true
            }
            None => false,
        });
        if !written
            && std::thread::current()
                .name()
                .is_some_and(|n| n.starts_with("oxitide-cast"))
        {
            if let Some(buffer) = CAST_CAPTURE.lock().unwrap().as_ref() {
                buffer.lock().unwrap().extend_from_slice(buf);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
