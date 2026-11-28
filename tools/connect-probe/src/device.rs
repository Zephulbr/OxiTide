//! The device side shared by `cast` and `probe2`: picking a device, the TLS
//! connection (TIDAL's Connect CA only; nothing is sent on a bad chain), and
//! probe 2's connection with its view of what the device reported.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

use crate::discover;
use crate::interrupt;
use crate::log::Log;
use crate::scrub::summarize;
use crate::tls;

/// TIDAL's controller pings every 15 s and gives up after 31 s of silence.
pub const PING_EVERY: Duration = Duration::from_secs(15);

/// Largest device message accepted (the Connect design's cap).
const MAX_MESSAGE: usize = 256 * 1024;

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub label: String,
}

/// `--device HOST:PORT` directly, else discovery, filtered by `--device NAME`.
pub async fn pick_device(log: &Log, wanted: Option<&str>, seconds: u64) -> Result<Endpoint> {
    if let Some(spec) = wanted {
        if let Some((host, port)) = spec.rsplit_once(':') {
            if let Ok(port) = port.parse::<u16>() {
                return Ok(Endpoint {
                    host: host.to_string(),
                    port,
                    label: format!("{host}:{port}"),
                });
            }
        }
    }
    let devices = discover::discover(log, seconds).await?;
    let wanted = wanted.map(str::to_lowercase);
    let matching: Vec<_> = devices
        .iter()
        .filter(|d| match &wanted {
            Some(w) => d.name.to_lowercase().contains(w),
            None => true,
        })
        .collect();
    match matching.as_slice() {
        [one] => Ok(Endpoint {
            host: one.host.clone(),
            port: one.port,
            label: one.label(),
        }),
        [] if devices.is_empty() => bail!(
            "no TIDAL Connect device found. Check that this PC is on the same network as the \
             device (not a guest network), that the device is on, and that Windows Firewall \
             allowed this program on private networks."
        ),
        [] => bail!("no device matches --device; see the list above"),
        _ => {
            bail!("more than one device found; rerun with --device \"<name>\" (see the list above)")
        }
    }
}

pub enum ConnectError {
    /// The chain did not verify against TIDAL's CA. Already logged with the
    /// presented chain; nothing was sent.
    Tls,
    Other(anyhow::Error),
}

impl ConnectError {
    pub fn into_anyhow(self) -> anyhow::Error {
        match self {
            ConnectError::Tls => anyhow!("TLS verification failed; nothing was sent to the device"),
            ConnectError::Other(e) => e,
        }
    }
}

/// Opens `wss://host:port`, trusting only TIDAL's Connect CA.
pub async fn connect(log: &Log, ep: &Endpoint, limit: Duration) -> Result<Ws, ConnectError> {
    let (config, verifier) = tls::client_config().map_err(ConnectError::Other)?;
    let url = format!("wss://{}:{}", ep.host, ep.port);
    log.line(format!(
        "Connecting to {} (TLS, trusting only TIDAL's Connect CA)...",
        ep.label
    ));
    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let attempt = tokio_tungstenite::connect_async_tls_with_config(
        url.as_str(),
        Some(ws_config),
        false,
        Some(Connector::Rustls(config)),
    );
    match tokio::time::timeout(limit, attempt).await {
        Err(_) => Err(ConnectError::Other(anyhow!(
            "timed out connecting to the device"
        ))),
        Ok(Err(e)) => {
            if let Some(failure) = verifier.failure() {
                log.line(failure);
                log.line("The device presented this certificate chain:");
                for cert in verifier.presented() {
                    log.plain(tls::to_pem(&cert));
                }
                return Err(ConnectError::Tls);
            }
            Err(ConnectError::Other(anyhow!(
                "could not connect to the device: {e}"
            )))
        }
        Ok(Ok((ws, _response))) => {
            log.line(format!(
                "TLS OK: the device certificate chains to TIDAL's CA ({} certificate(s) presented).",
                verifier.presented().len()
            ));
            Ok(ws)
        }
    }
}

fn id_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What one connection's device messages said. Probe 2 starts a fresh view
/// for every connection, so nothing from an earlier socket is mistaken for a
/// current report.
#[derive(Debug, Default)]
pub struct View {
    pub sessions_started: u32,
    pub session_id: Option<String>,
    pub joined: Option<bool>,
    pub session_ended: bool,
    /// The latest `playerState`.
    pub state: Option<String>,
    /// When the latest `notifyPlayerStatusChanged` arrived.
    pub last_status_at: Option<Instant>,
    pub progress: Option<(Instant, u64)>,
    /// `notifyMediaChanged`: (when, item id, media id).
    pub media: Vec<(Instant, Option<String>, Option<String>)>,
    /// `queueInfo.repeatMode` from `notifyQueueChanged`.
    pub repeat: Vec<(Instant, Value)>,
    /// `notifyDeviceStatusChanged`: (when, level, mute).
    pub volumes: Vec<(Instant, Option<f64>, Option<bool>)>,
    /// `notifyRequestResult`: (when, request id, result code).
    pub results: Vec<(Instant, u64, Value)>,
    pub server_errors: Vec<String>,
    /// Status reports with an unchanged state, not logged one by one.
    pub quiet_statuses: u64,
}

impl View {
    /// Applies one device message. Returns whether it is worth its own log
    /// line (repeated status reports with the same state are not: a WiiM
    /// sends one about every 0.5 s while playing).
    pub fn apply(&mut self, msg: &Value, now: Instant) -> bool {
        let command = msg.get("command").and_then(Value::as_str).unwrap_or("");
        match command {
            "notifySessionStarted" => {
                self.sessions_started += 1;
                self.session_id = msg.get("sessionId").map(id_string);
                self.joined = msg.get("joined").and_then(Value::as_bool);
            }
            "notifySessionEnded" => self.session_ended = true,
            "notifyPlayerStatusChanged" => {
                self.last_status_at = Some(now);
                if let Some(p) = msg.get("progress").and_then(Value::as_u64) {
                    self.progress = Some((now, p));
                }
                if let Some(state) = msg.get("playerState").and_then(Value::as_str) {
                    if self.state.as_deref() == Some(state) {
                        self.quiet_statuses += 1;
                        return false;
                    }
                    self.state = Some(state.to_string());
                }
            }
            "notifyMediaChanged" => {
                let item = msg.pointer("/mediaInfo/itemId").map(id_string);
                let media = msg.pointer("/mediaInfo/mediaId").map(id_string);
                self.media.push((now, item, media));
            }
            "notifyQueueChanged" => {
                if let Some(r) = msg.pointer("/queueInfo/repeatMode") {
                    self.repeat.push((now, r.clone()));
                }
            }
            "notifyDeviceStatusChanged" => {
                let volume = msg.get("volume");
                let level = volume
                    .and_then(|v| v.get("level").or(Some(v)))
                    .and_then(Value::as_f64);
                let mute = volume
                    .and_then(|v| v.get("mute"))
                    .or_else(|| msg.get("mute"))
                    .and_then(Value::as_bool);
                self.volumes.push((now, level, mute));
            }
            "notifyRequestResult" => {
                if let Some(id) = msg.get("requestId").and_then(Value::as_u64) {
                    let code = msg.get("resultCode").cloned().unwrap_or(Value::Null);
                    self.results.push((now, id, code));
                }
            }
            "notifyContentServerError" | "notifyQueueServerError" => {
                self.server_errors
                    .push(format!("{command}: {}", summarize(msg)));
            }
            _ => {}
        }
        true
    }

    pub fn current_item(&self) -> Option<&str> {
        self.media.last().and_then(|(_, item, _)| item.as_deref())
    }

    pub fn is(&self, state: &str) -> bool {
        self.state
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(state))
    }

    /// The result code for a request: `Some(code)` once it arrived (a
    /// non-numeric code is `-1`).
    pub fn result_for(&self, id: u64) -> Option<i64> {
        self.results
            .iter()
            .find(|(_, r, _)| *r == id)
            .map(|(_, _, c)| {
                c.as_i64()
                    .or_else(|| c.as_str().and_then(|s| s.parse().ok()))
                    .unwrap_or(-1)
            })
    }

    /// The last reported volume level, as reported.
    pub fn level(&self) -> Option<f64> {
        self.volumes.iter().rev().find_map(|(_, l, _)| *l)
    }

    /// Playing `item` per a status report that came after the device moved
    /// to it (an earlier PLAYING could belong to the previous queue).
    pub fn playing_item(&self, item: &str) -> bool {
        let Some((moved_at, Some(current), _)) = self.media.last() else {
            return false;
        };
        current == item && self.is("PLAYING") && self.last_status_at.is_some_and(|t| t >= *moved_at)
    }
}

/// Request ids keep counting across reconnects, so results never collide.
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

/// One open connection to the device (probe 2).
pub struct Device<'a> {
    log: &'a Log,
    ws: Ws,
    next_ping: Instant,
    pub closed: bool,
    /// Set for the cleanup, which must run after an interrupt.
    pub ignore_interrupt: bool,
}

impl<'a> Device<'a> {
    pub fn new(log: &'a Log, ws: Ws) -> Self {
        Self {
            log,
            ws,
            next_ping: Instant::now() + PING_EVERY,
            closed: false,
            ignore_interrupt: false,
        }
    }

    /// Sends a command with the next `requestId`; returns that id.
    pub async fn request(&mut self, mut msg: Value, describe: &str) -> Result<u64> {
        let id = NEXT_REQUEST.fetch_add(1, Ordering::SeqCst);
        msg["requestId"] = json!(id);
        self.log.line(format!("-> {describe} (requestId {id})"));
        self.ws.send(Message::text(msg.to_string())).await?;
        Ok(id)
    }

    /// Sends a message without a `requestId` (`startSession`, `endSession`).
    pub async fn send(&mut self, msg: Value, describe: &str) -> Result<()> {
        self.log.line(format!("-> {describe}"));
        self.ws.send(Message::text(msg.to_string())).await?;
        Ok(())
    }

    pub async fn close(&mut self) {
        let _ = self.ws.send(Message::Close(None)).await;
    }

    /// Reads device messages into `view` for up to `limit`, or until `done`
    /// holds, the socket closes or (unless ignored) an interrupt arrives.
    pub async fn observe(
        &mut self,
        view: &mut View,
        limit: Duration,
        done: impl Fn(&View) -> bool,
    ) -> Result<()> {
        let deadline = Instant::now() + limit;
        while !self.closed && !done(view) && !(interrupt::is_set() && !self.ignore_interrupt) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            if now >= self.next_ping {
                self.ws.send(Message::Ping(Default::default())).await?;
                self.next_ping = now + PING_EVERY;
            }
            let wait = deadline.min(self.next_ping) - now;
            let next = if self.ignore_interrupt {
                tokio::time::timeout(wait, self.ws.next()).await
            } else {
                tokio::select! {
                    r = tokio::time::timeout(wait, self.ws.next()) => r,
                    _ = interrupt::wait() => break,
                }
            };
            let Ok(next) = next else {
                continue;
            };
            match next {
                None => {
                    self.log.line("<- connection closed");
                    self.closed = true;
                }
                Some(Err(e)) => {
                    self.log.line(format!("<- connection error: {e}"));
                    self.closed = true;
                }
                Some(Ok(Message::Text(text))) => self.on_text(text.as_str(), view),
                Some(Ok(Message::Close(frame))) => {
                    self.log.line(format!(
                        "<- close frame {:?}",
                        frame.map(|f| (u16::from(f.code), f.reason.to_string()))
                    ));
                    self.closed = true;
                }
                Some(Ok(Message::Binary(b))) => self
                    .log
                    .line(format!("<- binary message ({} bytes)", b.len())),
                Some(Ok(_)) => {} // ping/pong frames
            }
        }
        Ok(())
    }

    fn on_text(&self, text: &str, view: &mut View) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            self.log
                .line(format!("<- non-JSON text message ({} bytes)", text.len()));
            return;
        };
        if msg.get("command").and_then(Value::as_str) == Some("notifySessionStarted") {
            if let Some(id) = msg.get("sessionId") {
                self.log.scrubber.add(&id_string(id), "connect-session");
            }
        }
        if view.apply(&msg, Instant::now()) {
            self.log.line(format!("<- {}", summarize(&msg)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_status_reports_are_counted_not_logged() {
        let mut v = View::default();
        let t = Instant::now();
        let status = |p: u64| json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING", "progress": p});
        assert!(v.apply(&status(500), t));
        assert!(!v.apply(&status(1000), t));
        assert!(!v.apply(&status(1500), t));
        assert_eq!(v.quiet_statuses, 2);
        assert_eq!(v.progress.map(|(_, p)| p), Some(1500));
        assert!(v.apply(
            &json!({"command": "notifyPlayerStatusChanged", "playerState": "PAUSED"}),
            t
        ));
        assert!(v.is("paused"));
    }

    #[test]
    fn playing_an_item_needs_a_status_after_the_move() {
        let mut v = View::default();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(10);
        v.apply(
            &json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING"}),
            t0,
        );
        v.apply(
            &json!({"command": "notifyMediaChanged", "mediaInfo": {"itemId": "i2", "mediaId": "2"}}),
            t1,
        );
        assert!(!v.playing_item("i2"), "the PLAYING came before the move");
        v.apply(
            &json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING", "progress": 10}),
            t1,
        );
        assert!(v.playing_item("i2"));
        assert!(!v.playing_item("i1"));
    }

    #[test]
    fn results_volume_and_session_are_read() {
        let mut v = View::default();
        let t = Instant::now();
        v.apply(
            &json!({"command": "notifyRequestResult", "requestId": 4, "resultCode": 0}),
            t,
        );
        v.apply(
            &json!({"command": "notifyRequestResult", "requestId": 5, "resultCode": "3"}),
            t,
        );
        assert_eq!(v.result_for(4), Some(0));
        assert_eq!(v.result_for(5), Some(3));
        assert_eq!(v.result_for(6), None);
        v.apply(
            &json!({"command": "notifyDeviceStatusChanged", "volume": {"level": 0.3, "mute": true}}),
            t,
        );
        assert_eq!(v.level(), Some(0.3));
        assert_eq!(v.volumes.last().unwrap().2, Some(true));
        v.apply(
            &json!({"command": "notifySessionStarted", "sessionId": "s-1", "joined": true}),
            t,
        );
        assert_eq!((v.sessions_started, v.joined), (1, Some(true)));
        assert_eq!(v.session_id.as_deref(), Some("s-1"));
    }
}
