//! One Connect session with a device: `wss://` with TIDAL's CA only, then
//! `startSession`, typed commands with their results, the device's messages
//! on a channel, a ping, and the reconnects of TC-D13.
//!
//! **Runtime.** A session runs on the Tokio runtime that calls
//! [`Session::connect`]: one driver task, spawned there, owns the socket. The
//! session owns no runtime of its own; the cast controller that creates it
//! (the adapter, later in M6b) owns one and shuts it down with
//! `shutdown_background` (spec §5.6). Dropping a [`Session`] aborts the
//! driver and drops the socket without `endSession`, which never blocks and
//! is safe inside an async command. Nothing runs before `connect` or after
//! the drop (spec §7).
//!
//! **Logging (spec §5.7).** Lines name the device by its `fn` and its TXT id
//! hashed. Tokens, the user id, session and queue ids, item ids and the
//! device's address never appear; device messages are not logged whole.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::{SinkExt, StreamExt};
use oxitide_tidal::connect_queue::RepeatMode;
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::WebSocketStream;

use crate::discover::Device;
use crate::error::{Error, Result};
use crate::ids::{DeviceId, SessionId};
use crate::messages::{self, DeviceMessage, Incoming, Load, MediaInfo, Outgoing, ServerAuth};
use crate::net::is_cast_target;
use crate::tls::{self, Trust};

/// Largest message accepted from a device (spec §6). A bigger one ends the
/// connection, which the session then treats as lost.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;

type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// Where to connect and what to call the device in logs.
#[derive(Clone)]
pub struct Target {
    /// The device's `fn`, which logs may show.
    pub name: String,
    /// The device's TXT `id`, logged hashed. `None` for an address typed in
    /// by hand (the bench).
    pub id: Option<DeviceId>,
    /// Must be a cast target (`net::is_cast_target`); never logged.
    pub addr: SocketAddrV4,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("name", &self.name)
            .field("id", &self.id)
            .field("addr", &"<redacted>")
            .finish()
    }
}

impl Target {
    /// A found device, at its preferred address. `None` if it has none.
    pub fn from_device(device: &Device) -> Option<Self> {
        Some(Self {
            name: device.name.clone(),
            id: Some(device.id.clone()),
            addr: device.addr()?,
        })
    }

    fn log_id(&self) -> String {
        self.id
            .as_ref()
            .map(DeviceId::hashed)
            .unwrap_or_else(|| "dev-none".into())
    }
}

/// What the caller hands in for a cast: the user id (`sessionCredential`,
/// as TIDAL desktop sends it) and the access token and quality for the
/// server infos. The crate never reads the keyring or refreshes; a new
/// token arrives through [`Session::update_server_info`]. `Debug` shows
/// neither.
#[derive(Clone)]
pub struct Credentials {
    pub user_id: String,
    pub auth: ServerAuth,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("user_id", &"<redacted>")
            .field("auth", &self.auth)
            .finish()
    }
}

/// The session's timings. The defaults are the spec's; tests shorten them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timing {
    /// For each of TCP, TLS and the WebSocket upgrade.
    pub connect_timeout: Duration,
    /// From `startSession` to `notifySessionStarted`.
    pub start_timeout: Duration,
    /// From a command to its `notifyRequestResult`.
    pub command_timeout: Duration,
    /// How often to ping (TIDAL's controller: 15 s).
    pub ping_every: Duration,
    /// A ping unanswered this long means the device is lost (TC-D13).
    pub pong_timeout: Duration,
    /// The wait before each reconnect; its length is the number of
    /// attempts (TC-D13: 2, 5 and 10 s).
    pub reconnect_backoff: Vec<Duration>,
    /// How long `end` waits for `notifySessionEnded` or the close.
    pub end_timeout: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            start_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(10),
            ping_every: Duration::from_secs(15),
            pong_timeout: Duration::from_secs(15),
            reconnect_backoff: vec![
                Duration::from_secs(2),
                Duration::from_secs(5),
                Duration::from_secs(10),
            ],
            end_timeout: Duration::from_secs(3),
        }
    }
}

/// Options for [`Session::connect`]. The trust anchors are not among them:
/// a session always trusts TIDAL's Connect CA, except in this crate's own
/// tests.
#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    pub timing: Timing,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) test_trust: Option<Trust>,
}

impl SessionOptions {
    fn trust(&self) -> Result<Trust> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(trust) = &self.test_trust {
            return Ok(trust.clone());
        }
        Trust::tidal()
    }

    /// Trusts a test CA (DER) instead of TIDAL's: for the fake receiver in
    /// other crates' tests, behind the `test-support` feature only.
    #[cfg(feature = "test-support")]
    pub fn trusting_test_ca(timing: Timing, ca_der: &[u8]) -> Self {
        Self {
            timing,
            test_trust: Some(Trust::from_ca_der(ca_der)),
        }
    }
}

/// What `notifySessionStarted` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub session_id: SessionId,
    /// The device resumed an earlier session (the bench after a dropped
    /// controller) rather than starting a new one.
    pub joined: bool,
}

/// Why a session gave up on its device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoneReason {
    /// Every reconnect failed ("Lost connection to <device>").
    Lost,
    /// A reconnect met a certificate that is not from TIDAL: no further
    /// attempt, nothing sent.
    CertificateRejected,
}

/// What a session reports on its event channel.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// A message from the device, in arrival order.
    Message(DeviceMessage),
    /// The socket closed without `notifySessionEnded`, or a ping went
    /// unanswered; reconnect attempt `attempt` of `of` starts after its
    /// backoff. Commands fail with [`Error::Disconnected`] meanwhile.
    Reconnecting { attempt: u32, of: u32 },
    /// A reconnect's `startSession` was answered. With `joined: false` the
    /// device started afresh and needs a new `loadCloudQueue`.
    Reconnected { started: Started },
    /// The session gave up; the channel closes after this.
    Gone(GoneReason),
    /// The session ended (`notifySessionEnded`, or `end`); the channel
    /// closes after this.
    Ended,
}

/// The receiving end of a session's events.
pub type Events = mpsc::UnboundedReceiver<SessionEvent>;

enum Op {
    Request {
        out: Outgoing,
        reply: oneshot::Sender<Result<()>>,
    },
    End {
        stop_casting: bool,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// A live session. Commands are sent in call order; each `async fn` returns
/// once the device answered it (`resultCode` 0) or failed.
pub struct Session {
    ops: mpsc::UnboundedSender<Op>,
    driver: JoinHandle<()>,
    auth: Mutex<ServerAuth>,
    session_id: Arc<Mutex<SessionId>>,
    timing: Timing,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

impl Session {
    /// Connects to `target` (TLS with TIDAL's CA only), sends `startSession`
    /// and waits for `notifySessionStarted`. Must run inside a Tokio
    /// runtime, which then runs the session.
    ///
    /// A chain that does not verify is [`Error::CertificateRejected`], and
    /// nothing at all was sent after the TLS handshake.
    pub async fn connect(
        target: Target,
        credentials: Credentials,
        options: SessionOptions,
    ) -> Result<(Session, Started, Events)> {
        let trust = options.trust()?;
        let timing = options.timing.clone();
        let link = Link {
            target,
            user_id: credentials.user_id,
            trust,
            timing: timing.clone(),
        };
        let (ws, started, early) = link.open().await?;
        let session_id = Arc::new(Mutex::new(started.session_id.clone()));
        let (ops_tx, ops_rx) = mpsc::unbounded_channel();
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        for message in early {
            let _ = events_tx.send(SessionEvent::Message(message));
        }
        let driver = Driver {
            link,
            ops: ops_rx,
            events: events_tx,
            pending: HashMap::new(),
            next_request: 1,
            session_id: session_id.clone(),
        };
        let driver = tokio::spawn(driver.run(ws));
        let session = Session {
            ops: ops_tx,
            driver,
            auth: Mutex::new(credentials.auth),
            session_id,
            timing,
        };
        Ok((session, started, events_rx))
    }

    /// The device's current session id (it changes when a reconnect does
    /// not rejoin), for `cast.json`.
    pub fn session_id(&self) -> SessionId {
        self.session_id.lock().unwrap().clone()
    }

    async fn request(&self, out: Outgoing) -> Result<()> {
        self.dispatch(out).await
    }

    /// Queues `out` for the device now, so commands go out in the order of
    /// these calls, and returns a future for its result that borrows
    /// nothing (the cast controller keeps several in flight).
    pub(crate) fn dispatch(&self, out: Outgoing) -> BoxFuture<'static, Result<()>> {
        debug_assert!(out.request, "{} has no requestId", out.name);
        let command = out.name;
        let (reply, answer) = oneshot::channel();
        let sent = self.ops.send(Op::Request { out, reply });
        let limit = self.timing.command_timeout;
        Box::pin(async move {
            sent.map_err(|_| Error::Disconnected)?;
            match timeout(limit, answer).await {
                Err(_) => Err(Error::NoResult { command }),
                Ok(Err(_)) => Err(Error::Disconnected),
                Ok(Ok(result)) => result,
            }
        })
    }

    /// [`Session::load`], queued now.
    pub(crate) fn dispatch_load(&self, load: &Load) -> BoxFuture<'static, Result<()>> {
        let out = messages::load_cloud_queue(load, &self.auth.lock().unwrap());
        self.dispatch(out)
    }

    /// [`Session::update_server_info`], queued now.
    pub(crate) fn dispatch_server_info(&self, auth: ServerAuth) -> BoxFuture<'static, Result<()>> {
        let out = messages::update_server_info(&auth);
        *self.auth.lock().unwrap() = auth;
        self.dispatch(out)
    }

    /// `loadCloudQueue` with both server infos built from the current
    /// credentials.
    pub async fn load(&self, load: &Load) -> Result<()> {
        self.dispatch_load(load).await
    }

    pub async fn play(&self) -> Result<()> {
        self.request(messages::play()).await
    }

    pub async fn pause(&self) -> Result<()> {
        self.request(messages::pause()).await
    }

    pub async fn seek(&self, position_ms: u64) -> Result<()> {
        self.request(messages::seek(position_ms)).await
    }

    /// `selectQueueItem`: next, previous and a click in the queue all come
    /// here (spec §5.2); selecting the current item restarts it.
    pub async fn select_item(&self, media: &MediaInfo) -> Result<()> {
        self.request(messages::select_queue_item(media)).await
    }

    /// The device's volume, 0–1.
    pub async fn set_volume(&self, level: f32) -> Result<()> {
        self.request(messages::set_volume(level)).await
    }

    pub async fn set_mute(&self, mute: bool) -> Result<()> {
        self.request(messages::set_mute(mute)).await
    }

    pub async fn set_repeat(&self, mode: RepeatMode) -> Result<()> {
        self.request(messages::set_repeat_mode(mode)).await
    }

    /// `refreshQueue`: the device re-reads the cloud queue after edits.
    pub async fn refresh_queue(&self, queue_id: &str) -> Result<()> {
        self.request(messages::refresh_queue(queue_id)).await
    }

    /// Replaces the token (and quality) the server infos carry, here and on
    /// the device (`updateServerInfo`). Later loads use it too.
    pub async fn update_server_info(&self, auth: ServerAuth) -> Result<()> {
        self.dispatch_server_info(auth).await
    }

    /// `endSession` (`stopCasting` stops the device's playback), then waits
    /// up to `Timing::end_timeout` for `notifySessionEnded` or the device's
    /// close. `Ok` once `endSession` went out. [`Error::Disconnected`] while
    /// the socket is down: then nothing could be sent.
    pub async fn end(self, stop_casting: bool) -> Result<()> {
        let (reply, answer) = oneshot::channel();
        self.ops
            .send(Op::End {
                stop_casting,
                reply,
            })
            .map_err(|_| Error::Disconnected)?;
        match timeout(self.timing.end_timeout * 2, answer).await {
            Err(_) => Err(Error::Timeout("endSession")),
            Ok(Err(_)) => Err(Error::Disconnected),
            Ok(Ok(result)) => result,
        }
    }
}

/// What the session needs to (re)open its connection.
struct Link {
    target: Target,
    user_id: String,
    trust: Trust,
    timing: Timing,
}

impl Link {
    /// TCP, TLS (TIDAL's CA, no name check), the WebSocket upgrade, then
    /// `startSession` until `notifySessionStarted`. Messages that arrive
    /// before it are returned, in order, for the event channel.
    async fn open(&self) -> Result<(Ws, Started, Vec<DeviceMessage>)> {
        let device = self.target.name.as_str();
        let id = self.target.log_id();
        let addr = self.target.addr;
        if !is_cast_target(*addr.ip()) {
            tracing::warn!(device, id, "connect: refused, not a local network address");
            return Err(Error::NotCastTarget);
        }
        let limit = self.timing.connect_timeout;
        tracing::info!(device, id, "connect: connecting (TIDAL's Connect CA only)");
        let tcp = timeout(limit, TcpStream::connect(addr))
            .await
            .map_err(|_| Error::Timeout("tcp connect"))?
            .map_err(|e| Error::Connect(e.to_string()))?;
        let _ = tcp.set_nodelay(true);

        let (config, verifier) = tls::client_config(&self.trust)?;
        let handshake = TlsConnector::from(config).connect(tls::placeholder_name(), tcp);
        let tls = match timeout(limit, handshake).await {
            Err(_) => return Err(Error::Timeout("tls handshake")),
            Ok(Err(e)) => {
                return Err(match verifier.failure() {
                    Some(reason) => {
                        tracing::warn!(
                            device,
                            id,
                            reason,
                            "connect: the device's certificate isn't from TIDAL; nothing was sent"
                        );
                        Error::CertificateRejected(reason)
                    }
                    None => Error::Connect(e.to_string()),
                })
            }
            Ok(Ok(tls)) => tls,
        };

        let request = format!("wss://{addr}/")
            .into_client_request()
            .map_err(|e| Error::WebSocket(e.to_string()))?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let upgrade = tokio_tungstenite::client_async_with_config(request, tls, Some(config));
        let mut ws = match timeout(limit, upgrade).await {
            Err(_) => return Err(Error::Timeout("websocket upgrade")),
            Ok(Err(e)) => return Err(Error::WebSocket(ws_error(&e).into())),
            Ok(Ok((ws, _response))) => ws,
        };

        send(&mut ws, messages::start_session(&self.user_id).body)
            .await
            .map_err(|e| Error::WebSocket(ws_error(&e).into()))?;
        let deadline = Instant::now() + self.timing.start_timeout;
        let mut early = Vec::new();
        loop {
            let frame = match timeout(
                deadline.saturating_duration_since(Instant::now()),
                ws.next(),
            )
            .await
            {
                Err(_) => return Err(Error::Timeout("startSession")),
                Ok(frame) => frame,
            };
            match frame {
                None | Some(Ok(Message::Close(_))) => return Err(Error::Disconnected),
                Some(Err(e)) => return Err(Error::WebSocket(ws_error(&e).into())),
                Some(Ok(Message::Text(text))) => match messages::parse(text.as_str()) {
                    Incoming::Message(DeviceMessage::SessionStarted { session_id, joined }) => {
                        tracing::info!(device, id, joined, "connect: session started");
                        let started = Started { session_id, joined };
                        return Ok((ws, started, early));
                    }
                    Incoming::Message(other) => early.push(other),
                    Incoming::Unknown(command) => {
                        tracing::debug!(device, command, "connect: dropped an unknown message")
                    }
                    Incoming::Invalid => {
                        tracing::debug!(device, "connect: ignored a message that is not JSON")
                    }
                },
                Some(Ok(_)) => {}
            }
        }
    }
}

/// A short, fixed description of a WebSocket error (no peer text).
fn ws_error(e: &tungstenite::Error) -> &'static str {
    use tungstenite::Error as E;
    match e {
        E::ConnectionClosed | E::AlreadyClosed => "connection closed",
        E::Io(_) => "connection error",
        E::Tls(_) => "tls error",
        E::Capacity(_) => "message over the size cap",
        E::Protocol(_) => "protocol error",
        E::WriteBufferFull(_) => "write buffer full",
        E::Utf8(_) => "invalid utf-8",
        E::AttackAttempt => "attack attempt",
        E::Url(_) => "bad url",
        E::Http(_) => "upgrade refused",
        E::HttpFormat(_) => "bad http",
    }
}

async fn send(ws: &mut Ws, body: Value) -> std::result::Result<(), tungstenite::Error> {
    ws.send(Message::text(body.to_string())).await
}

/// How one connection's service ended.
enum Served {
    /// The `Session` was dropped: stop, sending nothing more.
    Dropped,
    /// The session ended; every event is out.
    Done,
    /// The connection was lost; reconnect.
    Lost(&'static str),
}

struct Driver {
    link: Link,
    ops: mpsc::UnboundedReceiver<Op>,
    events: mpsc::UnboundedSender<SessionEvent>,
    /// Commands waiting for their `notifyRequestResult`, by `requestId`.
    pending: HashMap<u64, (&'static str, oneshot::Sender<Result<()>>)>,
    /// Keeps counting across reconnects, so results never collide.
    next_request: u64,
    session_id: Arc<Mutex<SessionId>>,
}

impl Driver {
    fn emit(&self, event: SessionEvent) {
        let _ = self.events.send(event);
    }

    async fn run(mut self, mut ws: Ws) {
        loop {
            match self.serve(&mut ws).await {
                Served::Dropped | Served::Done => return,
                Served::Lost(reason) => {
                    tracing::warn!(
                        device = self.link.target.name.as_str(),
                        id = self.link.target.log_id(),
                        reason,
                        "connect: lost the device"
                    );
                    for (_, (_, reply)) in self.pending.drain() {
                        let _ = reply.send(Err(Error::Disconnected));
                    }
                    drop(ws);
                    match self.reconnect().await {
                        Some(next) => ws = next,
                        None => return,
                    }
                }
            }
        }
    }

    async fn serve(&mut self, ws: &mut Ws) -> Served {
        let timing = self.link.timing.clone();
        let mut next_ping = Instant::now() + timing.ping_every;
        let mut ping_sent: Option<Instant> = None;
        let mut ending: Option<(oneshot::Sender<Result<()>>, Instant)> = None;
        loop {
            // While `endSession` waits for its answer, only its deadline
            // counts: a late pong must not turn the end into a reconnect.
            let wake = match (&ending, ping_sent) {
                (Some((_, deadline)), _) => *deadline,
                (None, Some(sent)) => sent + timing.pong_timeout,
                (None, None) => next_ping,
            };
            tokio::select! {
                op = self.ops.recv(), if ending.is_none() => match op {
                    None => return Served::Dropped,
                    Some(Op::Request { out, reply }) => {
                        if reply.is_closed() {
                            continue;
                        }
                        let request_id = self.next_request;
                        self.next_request += 1;
                        let mut body = out.body;
                        body["requestId"] = json!(request_id);
                        if send(ws, body).await.is_err() {
                            let _ = reply.send(Err(Error::Disconnected));
                            return Served::Lost("send failed");
                        }
                        tracing::debug!(
                            device = self.link.target.name.as_str(),
                            command = out.name,
                            request_id,
                            "connect: sent"
                        );
                        self.pending.retain(|_, (_, r)| !r.is_closed());
                        self.pending.insert(request_id, (out.name, reply));
                    }
                    Some(Op::End { stop_casting, reply }) => {
                        let session_id = self.session_id.lock().unwrap().clone();
                        let out = messages::end_session(&session_id, stop_casting);
                        if send(ws, out.body).await.is_err() {
                            let _ = reply.send(Err(Error::Disconnected));
                            return Served::Dropped;
                        }
                        tracing::info!(
                            device = self.link.target.name.as_str(),
                            stop_casting,
                            "connect: sent endSession"
                        );
                        ending = Some((reply, Instant::now() + timing.end_timeout));
                    }
                },
                frame = ws.next() => match frame {
                    None | Some(Ok(Message::Close(_))) | Some(Err(_)) if ending.is_some() => {
                        return self.finish(ws, ending.take().map(|(r, _)| r)).await;
                    }
                    None | Some(Ok(Message::Close(_))) => return Served::Lost("closed by the device"),
                    Some(Err(e)) => return Served::Lost(ws_error(&e)),
                    Some(Ok(Message::Pong(_))) => ping_sent = None,
                    Some(Ok(Message::Text(text))) => {
                        if self.on_text(text.as_str()) {
                            return self.finish(ws, ending.take().map(|(r, _)| r)).await;
                        }
                    }
                    Some(Ok(Message::Binary(_))) => {
                        tracing::debug!("connect: ignored a binary message");
                    }
                    Some(Ok(_)) => {}
                },
                _ = sleep_until(wake) => {
                    let now = Instant::now();
                    if let Some((_, deadline)) = &ending {
                        if now >= *deadline {
                            // `endSession` went out; the device did not confirm.
                            return self.finish(ws, ending.take().map(|(r, _)| r)).await;
                        }
                        continue;
                    }
                    match ping_sent {
                        Some(sent) if now >= sent + timing.pong_timeout => {
                            return Served::Lost("no pong");
                        }
                        Some(_) => {}
                        None if now >= next_ping => {
                            if ws.send(Message::Ping(Default::default())).await.is_err() {
                                return Served::Lost("ping failed");
                            }
                            ping_sent = Some(now);
                            next_ping = now + timing.ping_every;
                        }
                        None => {}
                    }
                }
            }
        }
    }

    /// Handles one text frame; true when it ended the session.
    fn on_text(&mut self, text: &str) -> bool {
        let device = self.link.target.name.as_str();
        let message = match messages::parse(text) {
            Incoming::Message(message) => message,
            Incoming::Unknown(command) => {
                tracing::debug!(device, command, "connect: dropped an unknown message");
                return false;
            }
            Incoming::Invalid => {
                tracing::debug!(device, "connect: ignored a message that is not JSON");
                return false;
            }
        };
        let ended = matches!(message, DeviceMessage::SessionEnded { .. });
        match &message {
            DeviceMessage::RequestResult {
                request_id,
                result_code,
            } => {
                if let Some((command, reply)) = self.pending.remove(request_id) {
                    let result = if *result_code == 0 {
                        Ok(())
                    } else {
                        tracing::warn!(
                            device,
                            command,
                            code = result_code,
                            "connect: the device refused a command"
                        );
                        Err(Error::Rejected {
                            command,
                            code: *result_code,
                        })
                    };
                    let _ = reply.send(result);
                }
            }
            DeviceMessage::ContentServerError(e) | DeviceMessage::QueueServerError(e) => {
                tracing::warn!(
                    device,
                    error_code = e.error_code,
                    status = e.status,
                    sub_status = e.sub_status,
                    "connect: the device reported a server error"
                );
            }
            DeviceMessage::SessionStarted { session_id, .. } => {
                *self.session_id.lock().unwrap() = session_id.clone();
            }
            _ => {}
        }
        self.emit(SessionEvent::Message(message));
        ended
    }

    /// The session is over: events first, then the caller of `end`.
    async fn finish(&mut self, ws: &mut Ws, reply: Option<oneshot::Sender<Result<()>>>) -> Served {
        tracing::info!(
            device = self.link.target.name.as_str(),
            "connect: session ended"
        );
        let _ = timeout(Duration::from_millis(200), ws.close(None)).await;
        for (_, (_, pending)) in self.pending.drain() {
            let _ = pending.send(Err(Error::Disconnected));
        }
        self.emit(SessionEvent::Ended);
        if let Some(reply) = reply {
            let _ = reply.send(Ok(()));
        }
        Served::Done
    }

    /// Up to `reconnect_backoff.len()` attempts, each after its wait.
    /// Commands meanwhile fail with `Disconnected`; an `end` stops trying.
    async fn reconnect(&mut self) -> Option<Ws> {
        let device = self.link.target.name.clone();
        let backoff = self.link.timing.reconnect_backoff.clone();
        let of = backoff.len() as u32;
        for (n, wait) in backoff.into_iter().enumerate() {
            let attempt = n as u32 + 1;
            self.emit(SessionEvent::Reconnecting { attempt, of });
            tracing::info!(device, attempt, of, "connect: reconnecting");
            let until = Instant::now() + wait;
            loop {
                tokio::select! {
                    op = self.ops.recv() => match op {
                        None => return None,
                        Some(Op::Request { reply, .. }) => {
                            let _ = reply.send(Err(Error::Disconnected));
                        }
                        Some(Op::End { reply, .. }) => {
                            let _ = reply.send(Err(Error::Disconnected));
                            return None;
                        }
                    },
                    _ = sleep_until(until) => break,
                }
            }
            match self.link.open().await {
                Ok((ws, started, early)) => {
                    *self.session_id.lock().unwrap() = started.session_id.clone();
                    tracing::info!(device, joined = started.joined, "connect: reconnected");
                    self.emit(SessionEvent::Reconnected { started });
                    for message in early {
                        self.emit(SessionEvent::Message(message));
                    }
                    return Some(ws);
                }
                Err(Error::CertificateRejected(_)) => {
                    self.emit(SessionEvent::Gone(GoneReason::CertificateRejected));
                    return None;
                }
                Err(e) => {
                    tracing::info!(device, attempt, error = %e, "connect: reconnect failed");
                }
            }
        }
        tracing::warn!(device, "connect: gave up reconnecting");
        self.emit(SessionEvent::Gone(GoneReason::Lost));
        None
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
