//! Test support: generated certificates, the recorded device messages, a
//! fake receiver on `127.0.0.1` and a log capture. Nothing here is built
//! outside this crate's tests. No real id or token appears.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;

/// Placeholders, shaped like the real values (a JWT-like token, a numeric
/// user id) so a leak check means something.
pub(crate) const FAKE_TOKEN: &str =
    "eyJmYWtlIjoidG9rZW4ifQ.eyJub3QiOiJyZWFsIn0.ZmFrZS1zaWduYXR1cmUtb25l";
pub(crate) const FAKE_TOKEN_2: &str =
    "eyJmYWtlIjoidG9rZW4ifQ.eyJyZW5ld2VkIjp0cnVlfQ.ZmFrZS1zaWduYXR1cmUtdHdv";
pub(crate) const FAKE_USER: &str = "987654321";
pub(crate) const FAKE_SESSION: &str = "00000000-0000-4000-8000-00000000a001";
pub(crate) const FAKE_QUEUE: &str = "00000000-0000-4000-8000-0000000c0001";

const FIXTURES: &str = include_str!("../fixtures/device_messages.json");

fn fixture_map() -> serde_json::Map<String, Value> {
    match serde_json::from_str::<Value>(FIXTURES).expect("fixtures parse") {
        Value::Object(map) => map,
        _ => panic!("fixtures are an object"),
    }
}

/// One recorded message as the device sends it (JSON text).
pub(crate) fn fixture(name: &str) -> String {
    fixture_map()
        .get(name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .to_string()
}

/// Every recorded message.
pub(crate) fn fixtures() -> Vec<String> {
    fixture_map()
        .into_iter()
        .filter(|(k, _)| !k.starts_with('_'))
        .map(|(_, v)| v.to_string())
        .collect()
}

/// A test CA and leaves, freshly generated (ECDSA P-256).
pub(crate) struct Certs {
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
    pub(crate) fn generate() -> Self {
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
}

/// What the fake saw, and how it behaves.
#[derive(Default)]
pub(crate) struct FakeState {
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
pub(crate) struct FakeReceiver {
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
    pub(crate) async fn start(cert: &CertificateDer<'static>, key: &[u8]) -> Self {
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
    pub(crate) fn swap_cert(&self, cert: &CertificateDer<'static>, key: &[u8]) {
        *self.state.acceptor.lock().unwrap() = Some(acceptor(cert, key));
    }

    fn ctl(&self, ctl: Ctl) {
        if let Some(tx) = self.state.ctl.lock().unwrap().as_ref() {
            let _ = tx.send(ctl);
        }
    }

    /// Sends raw text on the current connection.
    pub(crate) fn send(&self, text: impl Into<String>) {
        self.ctl(Ctl::Send(text.into()));
    }

    pub(crate) fn drop_connection(&self) {
        self.ctl(Ctl::Drop);
    }

    pub(crate) fn stall(&self) {
        self.ctl(Ctl::Stall);
    }

    pub(crate) fn set_code(&self, command: &str, code: i64) {
        self.state
            .codes
            .lock()
            .unwrap()
            .insert(command.into(), code);
    }

    pub(crate) fn set_silent(&self, command: &str) {
        self.state.silent.lock().unwrap().insert(command.into());
    }

    /// The commands received so far, by name.
    pub(crate) fn commands(&self) -> Vec<String> {
        self.state
            .received
            .lock()
            .unwrap()
            .iter()
            .map(|m| m["command"].as_str().unwrap_or("").to_string())
            .collect()
    }

    /// The last message received for `command`.
    pub(crate) fn last(&self, command: &str) -> Option<Value> {
        self.state
            .received
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["command"] == command)
            .cloned()
    }

    pub(crate) fn count(&self, command: &str) -> usize {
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
    match command {
        "startSession" => {
            let joined = if first {
                state.joined_first.load(Ordering::SeqCst)
            } else {
                state.joined_later.load(Ordering::SeqCst)
            };
            out.push(json!({"command": "notifySessionStarted", "sessionId": FAKE_SESSION, "joined": joined}));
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
            if msg["autoplay"] == true {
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

async fn serve(tcp: TcpStream, acceptor: TlsAcceptor, state: Arc<FakeState>, first: bool) {
    let tls = match acceptor.accept(tcp).await {
        Ok(tls) => tls,
        Err(_) => {
            state.tls_failures.fetch_add(1, Ordering::SeqCst);
            state.closed.fetch_add(1, Ordering::SeqCst);
            return;
        }
    };
    let Ok(mut ws) = tokio_tungstenite::accept_async(tls).await else {
        state.closed.fetch_add(1, Ordering::SeqCst);
        return;
    };
    state.upgrades.fetch_add(1, Ordering::SeqCst);
    let (tx, mut rx) = mpsc::unbounded_channel();
    *state.ctl.lock().unwrap() = Some(tx);
    let mut stalled = false;
    loop {
        tokio::select! {
            ctl = rx.recv() => match ctl {
                None | Some(Ctl::Drop) => break,
                Some(Ctl::Stall) => stalled = true,
                Some(Ctl::Send(text)) => {
                    if ws.send(Message::text(text)).await.is_err() {
                        break;
                    }
                }
            },
            frame = ws.next(), if !stalled => match frame {
                Some(Ok(Message::Text(text))) => {
                    let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                    state.received.lock().unwrap().push(msg.clone());
                    // A silent end leaves the socket open and goes quiet:
                    // no confirmation, no close, no more pongs.
                    let silent_end = msg["command"] == "endSession"
                        && state.silent.lock().unwrap().contains("endSession");
                    stalled = silent_end;
                    let ending = msg["command"] == "endSession" && !silent_end;
                    for reply in answer(&state, &msg, first) {
                        if ws.send(Message::text(reply.to_string())).await.is_err() {
                            break;
                        }
                    }
                    if ending {
                        let _ = ws.close(None).await;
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
///
/// One global subscriber writes to the capturing thread's buffer only. A
/// thread-local default would race the other tests over tracing's cached
/// per-callsite interest and lose events.
pub(crate) struct LogCapture {
    buffer: Arc<Mutex<Vec<u8>>>,
}

thread_local! {
    static CAPTURE: std::cell::RefCell<Option<Arc<Mutex<Vec<u8>>>>> =
        const { std::cell::RefCell::new(None) };
}

impl LogCapture {
    pub(crate) fn start() -> Self {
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
        Self { buffer }
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.buffer.lock().unwrap()).into_owned()
    }
}

impl Drop for LogCapture {
    fn drop(&mut self) {
        CAPTURE.with(|c| *c.borrow_mut() = None);
    }
}

/// Writes to the current thread's capture buffer, or nowhere.
struct ThreadWriter;

impl Write for ThreadWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        CAPTURE.with(|c| {
            if let Some(buffer) = c.borrow().as_ref() {
                buffer.lock().unwrap().extend_from_slice(buf);
            }
        });
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
