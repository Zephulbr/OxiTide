//! The cast log (spec `2026-11-25-oxitide-tidal-connect-design.md` §8, "Preview cast
//! log") and its *Copy cast report*.
//!
//! `<logs dir>/<log prefix>-cast.jsonl`, one JSON object per line:
//! `{"at": <Unix seconds>, "event": "<kind>", ...fields}`. Typed events only
//! ([`CastEvent`]), so no free text can carry a secret: no token, user id, session or
//! queue id, or device address; a device appears by its name only, and a failed command
//! by a `&'static str`.
//!
//! - [`CastLog::record`] never blocks: it hands the event to a writer thread through a
//!   bounded channel (an event that finds the channel full is dropped). It does nothing
//!   while the setting is off, and no thread exists until the first record.
//! - When the writer opens the file, entries older than [`KEEP_DAYS`] days are dropped;
//!   past [`MAX_BYTES`] the oldest half of the lines goes.
//! - [`CastLog::report`] is plain text for the last [`REPORT_DAYS`] days: the app
//!   version and identity, the OS, a count per event kind and the events in order.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Entries older than this are dropped when the file is opened.
pub const KEEP_DAYS: i64 = 14;
/// The report's window.
pub const REPORT_DAYS: i64 = 7;
/// The file's cap; past it the oldest half of the lines is dropped.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// Events waiting for the writer; one that finds the channel full is dropped.
const CHANNEL_CAP: usize = 256;
/// How long a report waits for the writer to hand over the file.
const READ_WAIT: Duration = Duration::from_secs(2);
const DAY_S: i64 = 86_400;

/// `<logs dir>/<log prefix>-cast.jsonl`. Its `.jsonl` suffix keeps it out of the daily
/// log's rotation and of the diagnostics' `*.log` reads.
pub fn cast_log_path() -> Option<PathBuf> {
    crate::config::logs_dir()
        .map(|dir| dir.join(format!("{}-cast.jsonl", crate::identity::LOG_PREFIX)))
}

/// Who started a cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartedBy {
    Desktop,
    Phone,
}

/// Why a cast ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// *Stop* on the desktop.
    User,
    /// `remote_stop_cast` from the phone.
    Phone,
    /// The quit dialog's (or the setting's) *Stop the device*.
    Quit,
    /// The quit dialog's (or the setting's) *Leave it playing*.
    LeftPlaying,
    /// An exit that cannot ask (TC-D10: the updater, an OS shutdown, a second instance).
    Exit,
    /// The device ended the session (`notifySessionEnded`).
    DeviceEnded,
    /// Another device was picked while casting (T66): this cast stopped as *Stop*
    /// does and the next one starts where it was.
    Switched,
    /// A PC output was picked while casting (T66): playback moves back to the PC.
    ToPc,
    /// Lost after the reconnects (TC-D13).
    Lost,
    /// A refresh failed: signed out of TIDAL (§5.5).
    SignedOut,
    /// A second server error (§5.7).
    ServerError,
    /// The `loadCloudQueue` failed (§5.7).
    LoadFailed,
    /// A reconnect met a certificate that is not TIDAL's (TC-D7).
    CertificateRejected,
    /// The cloud queue's base answered 404 / 410 (§5.7, "TIDAL changed Connect").
    ConnectChanged,
}

/// Which server a `notify*ServerError` named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerErrorKind {
    Content,
    Queue,
}

/// The device's first status after a token renewal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextState {
    Playing,
    Paused,
    Buffering,
    Idle,
    Stopped,
    Unknown,
    /// No status arrived in the adapter's wait.
    NoReport,
}

impl From<oxitide_connect::PlayerState> for NextState {
    fn from(state: oxitide_connect::PlayerState) -> Self {
        use oxitide_connect::PlayerState as P;
        match state {
            P::Playing => Self::Playing,
            P::Paused => Self::Paused,
            P::Buffering => Self::Buffering,
            P::Idle => Self::Idle,
            P::Stopped => Self::Stopped,
            P::Unknown => Self::Unknown,
        }
    }
}

/// What the next start's reattach found (TC-D11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReattachFound {
    Playing,
    Paused,
    Stopped,
    Gone,
    /// The device rejoined but told nothing of its state in the adapter's wait.
    Unknown,
}

/// One cast-log event. `C` is the failed command's name: a `&'static str` when an event
/// is recorded (so no runtime text can be passed), a `String` when the file is read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum CastEvent<C = &'static str> {
    /// `device` is the device's name, never its id or address.
    CastStarted {
        by: StartedBy,
        device: String,
    },
    CastStopped {
        reason: StopReason,
        /// With `device_ended`: the `suspended` key of the device's
        /// `notifySessionEnded`, as sent (its meaning is what the WiiM smoke finds
        /// out). Absent otherwise, and in lines written before it existed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suspended: Option<bool>,
    },
    /// A command whose `resultCode` was not 0.
    CommandFailed {
        command: C,
        code: i64,
    },
    ServerError {
        kind: ServerErrorKind,
        error_code: Option<i64>,
        status: Option<i64>,
        sub_status: Option<i64>,
    },
    SocketLost,
    Reconnect {
        attempt: u32,
        ok: bool,
        joined: bool,
    },
    TokenRenewed {
        next_state: NextState,
    },
    Reattach {
        found: ReattachFound,
        progress_ms: u64,
        since_quit_s: u64,
    },
}

/// Every kind, in the report's order.
pub const KINDS: [&str; 8] = [
    "cast_started",
    "cast_stopped",
    "command_failed",
    "server_error",
    "socket_lost",
    "reconnect",
    "token_renewed",
    "reattach",
];

impl<C> CastEvent<C> {
    /// A cast's end, for every reason but the device's own (`suspended` unknown).
    pub fn stopped(reason: StopReason) -> Self {
        Self::CastStopped {
            reason,
            suspended: None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::CastStarted { .. } => KINDS[0],
            Self::CastStopped { .. } => KINDS[1],
            Self::CommandFailed { .. } => KINDS[2],
            Self::ServerError { .. } => KINDS[3],
            Self::SocketLost => KINDS[4],
            Self::Reconnect { .. } => KINDS[5],
            Self::TokenRenewed { .. } => KINDS[6],
            Self::Reattach { .. } => KINDS[7],
        }
    }
}

/// One line of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry<C = &'static str> {
    /// Unix seconds.
    pub at: i64,
    #[serde(flatten)]
    pub event: CastEvent<C>,
}

/// An entry read back from the file.
pub type StoredEntry = Entry<String>;

type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

enum Msg {
    Record(Entry),
    Read(mpsc::Sender<Vec<StoredEntry>>),
}

/// What the report's header names.
#[derive(Debug, Clone)]
pub struct ReportHeader {
    /// Product, version, identity and build kind.
    pub app: String,
    pub os: String,
    pub log_on: bool,
}

impl ReportHeader {
    /// This build and this machine (runs `ver` on Windows: call it off the main thread).
    pub fn current(log_on: bool) -> Self {
        let identity = if cfg!(feature = "release-identity") {
            "release"
        } else {
            "preview"
        };
        let build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        Self {
            app: format!(
                "{} {} ({identity} identity, {build} build)",
                crate::identity::PRODUCT_NAME,
                env!("CARGO_PKG_VERSION")
            ),
            os: crate::diagnostics::os_description(),
            log_on,
        }
    }
}

pub struct CastLog {
    path: Option<PathBuf>,
    enabled: AtomicBool,
    writer: Mutex<Option<SyncSender<Msg>>>,
    clock: Clock,
    max_bytes: u64,
    /// Taken by the writer around each write (uncontended outside tests, which hold it
    /// to stall the writer).
    gate: Arc<Mutex<()>>,
}

impl CastLog {
    /// Off until [`CastLog::set_enabled`] (startup applies the setting).
    pub fn with_path(path: Option<PathBuf>) -> Self {
        Self::with_clock(path, Arc::new(super::now_unix), MAX_BYTES)
    }

    fn with_clock(path: Option<PathBuf>, clock: Clock, max_bytes: u64) -> Self {
        Self {
            path,
            enabled: AtomicBool::new(false),
            writer: Mutex::new(None),
            clock,
            max_bytes,
            gate: Arc::default(),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Records `event` with the time now. Never blocks; nothing happens while the log is
    /// off. The first record starts the writer thread.
    pub fn record(&self, event: CastEvent) {
        if !self.is_enabled() {
            return;
        }
        let event = match event {
            CastEvent::CastStarted { by, device } => CastEvent::CastStarted {
                by,
                device: super::clean_name(&device),
            },
            other => other,
        };
        let entry = Entry {
            at: (self.clock)(),
            event,
        };
        let Some(writer) = self.writer() else {
            return;
        };
        if writer.try_send(Msg::Record(entry)).is_err() {
            tracing::debug!("connect: the cast log is behind; an event was dropped");
        }
    }

    /// The report text for the last [`REPORT_DAYS`] days (reads the file: call it off
    /// the main thread).
    pub fn report(&self) -> String {
        self.report_with(&ReportHeader::current(self.is_enabled()))
    }

    pub fn report_with(&self, header: &ReportHeader) -> String {
        report_text(&self.entries(), (self.clock)(), header)
    }

    /// Every entry in the file, oldest first; after what the writer still had queued.
    pub fn entries(&self) -> Vec<StoredEntry> {
        let writer = self.writer.lock().unwrap().clone();
        if let Some(writer) = writer {
            let (reply, answer) = mpsc::channel();
            if writer.send(Msg::Read(reply)).is_ok() {
                if let Ok(entries) = answer.recv_timeout(READ_WAIT) {
                    return entries;
                }
            }
        }
        self.path
            .as_deref()
            .map(|path| parse(&read_lines(path)))
            .unwrap_or_default()
    }

    fn writer(&self) -> Option<SyncSender<Msg>> {
        let mut slot = self.writer.lock().unwrap();
        if let Some(writer) = slot.as_ref() {
            return Some(writer.clone());
        }
        let path = self.path.clone()?;
        let (sender, receiver) = mpsc::sync_channel(CHANNEL_CAP);
        let clock = self.clock.clone();
        let max_bytes = self.max_bytes;
        let gate = self.gate.clone();
        let spawned = std::thread::Builder::new()
            .name("oxitide-cast-log".into())
            .spawn(move || run(&path, receiver, clock, max_bytes, gate));
        if let Err(e) = spawned {
            tracing::warn!("connect: the cast log's writer did not start: {e}");
            return None;
        }
        *slot = Some(sender.clone());
        Some(sender)
    }

    #[cfg(test)]
    fn writer_started(&self) -> bool {
        self.writer.lock().unwrap().is_some()
    }
}

/// The writer thread: prune on open, then append, cap, and hand the file to reports.
/// Ends when the log is dropped.
fn run(path: &Path, receiver: Receiver<Msg>, clock: Clock, max_bytes: u64, gate: Arc<Mutex<()>>) {
    let mut len = open(path, clock(), max_bytes);
    for msg in receiver {
        match msg {
            Msg::Record(entry) => {
                let _gate = gate.lock().unwrap_or_else(|e| e.into_inner());
                match append(path, &entry) {
                    Ok(written) => len += written,
                    Err(e) => tracing::warn!("connect: could not write the cast log: {e}"),
                }
                if len > max_bytes {
                    len = compact(path, max_bytes);
                }
            }
            Msg::Read(reply) => {
                let _ = reply.send(parse(&read_lines(path)));
            }
        }
    }
}

/// Drops entries older than [`KEEP_DAYS`] (and lines that do not read), keeps the cap,
/// and returns the file's length.
fn open(path: &Path, now: i64, max_bytes: u64) -> u64 {
    let lines = read_lines(path);
    let cutoff = now - KEEP_DAYS * DAY_S;
    let kept: Vec<&String> = lines
        .iter()
        .filter(|line| {
            serde_json::from_str::<StoredEntry>(line).is_ok_and(|entry| entry.at >= cutoff)
        })
        .collect();
    if kept.len() != lines.len() {
        rewrite(path, kept.iter().map(|line| line.as_str()));
    }
    let len = file_len(path);
    if len > max_bytes {
        compact(path, max_bytes)
    } else {
        len
    }
}

/// Drops the older half of the lines (again, while the rest is still past the cap);
/// returns the new length.
fn compact(path: &Path, max_bytes: u64) -> u64 {
    let lines = read_lines(path);
    let mut start = lines.len() / 2;
    let size = |from: usize| {
        lines[from..]
            .iter()
            .map(|l| l.len() as u64 + 1)
            .sum::<u64>()
    };
    while size(start) > max_bytes && start + 1 < lines.len() {
        start += (lines.len() - start) / 2;
    }
    rewrite(path, lines[start..].iter().map(String::as_str));
    file_len(path)
}

fn rewrite<'a>(path: &Path, lines: impl Iterator<Item = &'a str>) {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    if let Err(e) = super::write_atomic(path, &text) {
        tracing::warn!("connect: could not trim the cast log: {e}");
    }
}

fn append(path: &Path, entry: &Entry) -> std::io::Result<u64> {
    let mut line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    line.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(line.as_bytes())?;
    Ok(line.len() as u64)
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// The file's complete, non-empty lines.
fn read_lines(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let complete = match text.rfind('\n') {
        Some(end) => &text[..end],
        None => "",
    };
    complete
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// The lines that read as entries, in file order.
fn parse(lines: &[String]) -> Vec<StoredEntry> {
    lines
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The report for the entries of the [`REPORT_DAYS`] days before `now`.
pub fn report_text(entries: &[StoredEntry], now: i64, header: &ReportHeader) -> String {
    use std::fmt::Write as _;
    let cutoff = now - REPORT_DAYS * DAY_S;
    let recent: Vec<&StoredEntry> = entries
        .iter()
        .filter(|entry| entry.at >= cutoff && entry.at <= now + DAY_S)
        .collect();
    let mut out = String::new();
    let _ = writeln!(out, "Cast report: the last {REPORT_DAYS} days");
    let _ = writeln!(out, "App: {}", header.app);
    let _ = writeln!(out, "OS: {}", header.os);
    let _ = writeln!(
        out,
        "Cast log: {}",
        if header.log_on { "on" } else { "off" }
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Events: {}", recent.len());
    for kind in KINDS {
        let count = recent.iter().filter(|e| e.event.kind() == kind).count();
        let _ = writeln!(out, "  {kind}: {count}");
    }
    let _ = writeln!(out);
    if recent.is_empty() {
        let _ = writeln!(out, "No cast events in the last {REPORT_DAYS} days.");
    } else {
        for entry in recent {
            let time = UNIX_EPOCH + Duration::from_secs(entry.at.max(0) as u64);
            let details = describe(&entry.event);
            let _ = writeln!(
                out,
                "{}  {}{}{details}",
                crate::library::rfc3339_utc(time),
                entry.event.kind(),
                if details.is_empty() { "" } else { "  " }
            );
        }
    }
    out
}

/// A value's wire name (`"desktop"`, `"left_playing"`, …).
fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn optional(value: Option<i64>) -> String {
    value.map_or_else(|| "-".to_string(), |v| v.to_string())
}

fn describe(event: &CastEvent<String>) -> String {
    match event {
        CastEvent::CastStarted { by, device } => {
            format!("by {} on {:?}", wire(by), super::clean_name(device))
        }
        CastEvent::CastStopped {
            reason,
            suspended: None,
        } => format!("reason {}", wire(reason)),
        CastEvent::CastStopped {
            reason,
            suspended: Some(suspended),
        } => format!("reason {} suspended {suspended}", wire(reason)),
        CastEvent::CommandFailed { command, code } => {
            // Only what a `&'static str` command name can hold.
            let command: String = command
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(40)
                .collect();
            format!("{command} resultCode {code}")
        }
        CastEvent::ServerError {
            kind,
            error_code,
            status,
            sub_status,
        } => format!(
            "{} errorCode {} status {} subStatus {}",
            wire(kind),
            optional(*error_code),
            optional(*status),
            optional(*sub_status)
        ),
        CastEvent::SocketLost => String::new(),
        CastEvent::Reconnect {
            attempt,
            ok,
            joined,
        } => format!("attempt {attempt} ok {ok} joined {joined}"),
        CastEvent::TokenRenewed { next_state } => format!("next state {}", wire(next_state)),
        CastEvent::Reattach {
            found,
            progress_ms,
            since_quit_s,
        } => format!(
            "found {} progress {progress_ms} ms, {since_quit_s} s after the quit",
            wire(found)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::tests::temp_dir;
    use std::sync::atomic::AtomicI64;
    use std::time::Instant;

    const NOW: i64 = 1_764_331_200; // 2025-11-28T12:00:00Z

    fn fixed_clock(at: Arc<AtomicI64>) -> Clock {
        Arc::new(move || at.load(Ordering::SeqCst))
    }

    fn log_at(path: &Path, now: i64, max_bytes: u64) -> (CastLog, Arc<AtomicI64>) {
        let at = Arc::new(AtomicI64::new(now));
        let log = CastLog::with_clock(Some(path.to_path_buf()), fixed_clock(at.clone()), max_bytes);
        log.set_enabled(true);
        (log, at)
    }

    fn header() -> ReportHeader {
        ReportHeader {
            app: "OxiTide Preview 2.0.0-0 (preview identity, debug build)".into(),
            os: "Test OS".into(),
            log_on: true,
        }
    }

    /// One of each kind.
    fn every_event() -> Vec<CastEvent> {
        vec![
            CastEvent::CastStarted {
                by: StartedBy::Desktop,
                device: "Living room".into(),
            },
            CastEvent::CommandFailed {
                command: "setVolume",
                code: 3,
            },
            CastEvent::ServerError {
                kind: ServerErrorKind::Content,
                error_code: Some(7003),
                status: Some(401),
                sub_status: Some(11003),
            },
            CastEvent::ServerError {
                kind: ServerErrorKind::Queue,
                error_code: None,
                status: Some(500),
                sub_status: None,
            },
            CastEvent::SocketLost,
            CastEvent::Reconnect {
                attempt: 1,
                ok: true,
                joined: true,
            },
            CastEvent::TokenRenewed {
                next_state: NextState::Playing,
            },
            CastEvent::stopped(StopReason::LeftPlaying),
            CastEvent::Reattach {
                found: ReattachFound::Paused,
                progress_ms: 61_000,
                since_quit_s: 3_600,
            },
            CastEvent::CastStarted {
                by: StartedBy::Phone,
                device: "Kitchen".into(),
            },
            CastEvent::stopped(StopReason::Lost),
            CastEvent::CastStopped {
                reason: StopReason::DeviceEnded,
                suspended: Some(true),
            },
        ]
    }

    fn write_entries(path: &Path, entries: &[(i64, CastEvent)]) {
        let mut text = String::new();
        for (at, event) in entries {
            text.push_str(
                &serde_json::to_string(&Entry {
                    at: *at,
                    event: event.clone(),
                })
                .unwrap(),
            );
            text.push('\n');
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn off_writes_nothing_and_starts_no_thread() {
        let dir = temp_dir("log-off");
        let path = dir.join("cast.jsonl");
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        log.set_enabled(false);
        for event in every_event() {
            log.record(event);
        }
        assert!(!log.writer_started(), "no thread while off");
        assert!(!path.exists());
        assert!(log.entries().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn events_are_written_as_typed_lines_in_order() {
        let dir = temp_dir("log-lines");
        let path = dir.join("logs").join("cast.jsonl");
        let (log, at) = log_at(&path, NOW, MAX_BYTES);
        assert!(!log.writer_started(), "no thread until the first record");
        for (n, event) in every_event().into_iter().enumerate() {
            at.store(NOW + n as i64, Ordering::SeqCst);
            log.record(event);
        }
        assert!(log.writer_started());
        let entries = log.entries();
        assert_eq!(entries.len(), every_event().len());
        assert!(entries.windows(2).all(|w| w[0].at < w[1].at));
        assert_eq!(entries[0].event.kind(), "cast_started");
        let first = std::fs::read_to_string(&path).unwrap();
        let first = first.lines().next().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(first).unwrap(),
            serde_json::json!({"at": NOW, "event": "cast_started", "by": "desktop", "device": "Living room"})
        );
        assert_eq!(
            entries[1].event,
            CastEvent::CommandFailed {
                command: "setVolume".to_string(),
                code: 3
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// T66: the device's own end carries its `suspended` key; other ends and older lines
    /// have none.
    #[test]
    fn a_device_end_carries_suspended_and_older_lines_still_read() {
        let dir = temp_dir("log-suspended");
        let path = dir.join("cast.jsonl");
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        log.record(CastEvent::CastStopped {
            reason: StopReason::DeviceEnded,
            suspended: Some(false),
        });
        log.record(CastEvent::stopped(StopReason::Switched));
        log.entries();
        let lines = read_lines(&path);
        let parsed: Vec<serde_json::Value> = lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            parsed[0],
            serde_json::json!({"at": NOW, "event": "cast_stopped", "reason": "device_ended", "suspended": false})
        );
        assert_eq!(
            parsed[1],
            serde_json::json!({"at": NOW, "event": "cast_stopped", "reason": "switched"})
        );
        let report = log.report_with(&header());
        assert!(
            report.contains("reason device_ended suspended false"),
            "{report}"
        );
        assert!(report.contains("reason switched\n"), "{report}");
        let old: StoredEntry =
            serde_json::from_str(r#"{"at": 1, "event": "cast_stopped", "reason": "device_ended"}"#)
                .unwrap();
        assert_eq!(old.event, CastEvent::stopped(StopReason::DeviceEnded));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn record_never_waits_for_the_writer() {
        let dir = temp_dir("log-nonblocking");
        let path = dir.join("cast.jsonl");
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        let stalled = log.gate.lock().unwrap();
        let started = Instant::now();
        for _ in 0..100 {
            log.record(CastEvent::SocketLost);
        }
        let took = started.elapsed();
        assert!(took < Duration::from_millis(500), "record took {took:?}");
        // The writer is stuck on the first event: at most that one line exists.
        assert!(read_lines(&path).len() <= 1);
        drop(stalled);
        assert_eq!(
            log.entries().len(),
            100,
            "every event lands once it is free"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_full_channel_drops_instead_of_blocking() {
        let dir = temp_dir("log-full");
        let path = dir.join("cast.jsonl");
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        let stalled = log.gate.lock().unwrap();
        let started = Instant::now();
        for _ in 0..(CHANNEL_CAP * 3) {
            log.record(CastEvent::SocketLost);
        }
        assert!(started.elapsed() < Duration::from_millis(500));
        drop(stalled);
        let written = log.entries().len();
        assert!(
            (CHANNEL_CAP..CHANNEL_CAP * 3).contains(&written),
            "{written} written"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn opening_drops_entries_older_than_fourteen_days() {
        let dir = temp_dir("log-keep");
        let path = dir.join("cast.jsonl");
        write_entries(
            &path,
            &[
                (NOW - 20 * DAY_S, CastEvent::SocketLost),
                (NOW - 15 * DAY_S, CastEvent::stopped(StopReason::User)),
                (
                    NOW - 13 * DAY_S,
                    CastEvent::Reconnect {
                        attempt: 2,
                        ok: false,
                        joined: false,
                    },
                ),
            ],
        );
        // A torn or foreign line is dropped with them.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("not json\n");
        std::fs::write(&path, text).unwrap();
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        log.record(CastEvent::SocketLost);
        let entries = log.entries();
        let ages: Vec<i64> = entries.iter().map(|e| (NOW - e.at) / DAY_S).collect();
        assert_eq!(ages, vec![13, 0]);
        assert_eq!(read_lines(&path).len(), 2, "the file itself was trimmed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn past_the_cap_the_oldest_half_goes() {
        let dir = temp_dir("log-cap");
        let path = dir.join("cast.jsonl");
        let cap = 4096;
        let (log, at) = log_at(&path, NOW, cap);
        for n in 0..400 {
            at.store(NOW + n, Ordering::SeqCst);
            log.record(CastEvent::Reconnect {
                attempt: n as u32,
                ok: true,
                joined: false,
            });
            if n % 100 == 99 {
                // Let the writer catch up: past the channel's room a record is dropped.
                log.entries();
            }
        }
        let entries = log.entries();
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len <= cap, "{len} bytes");
        assert!(entries.len() > 10, "{} kept", entries.len());
        assert_eq!(entries.last().unwrap().at, NOW + 399, "the newest stays");
        assert!(entries[0].at > NOW, "the oldest went");

        // An oversized file is cut when it is opened too.
        drop(log);
        let lines: Vec<(i64, CastEvent)> =
            (0..400).map(|n| (NOW + n, CastEvent::SocketLost)).collect();
        write_entries(&path, &lines);
        let (log, _) = log_at(&path, NOW + 500, cap);
        log.record(CastEvent::SocketLost);
        assert_eq!(log.entries().last().unwrap().at, NOW + 500);
        assert!(std::fs::metadata(&path).unwrap().len() <= cap);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_report_covers_seven_days_with_counts_and_order() {
        let dir = temp_dir("log-report");
        let path = dir.join("cast.jsonl");
        write_entries(
            &path,
            &[
                (
                    NOW - 8 * DAY_S,
                    CastEvent::CastStarted {
                        by: StartedBy::Desktop,
                        device: "Old".into(),
                    },
                ),
                (
                    NOW - 6 * DAY_S,
                    CastEvent::CastStarted {
                        by: StartedBy::Desktop,
                        device: "Living room".into(),
                    },
                ),
                (NOW - 6 * DAY_S + 60, CastEvent::SocketLost),
                (
                    NOW - 6 * DAY_S + 70,
                    CastEvent::Reconnect {
                        attempt: 1,
                        ok: true,
                        joined: true,
                    },
                ),
                (NOW - 3600, CastEvent::stopped(StopReason::LeftPlaying)),
            ],
        );
        // The writer has not started: the report reads the file itself.
        let at = Arc::new(AtomicI64::new(NOW));
        let log = CastLog::with_clock(Some(path.clone()), fixed_clock(at), MAX_BYTES);
        let report = log.report_with(&header());
        assert!(report.contains("App: OxiTide Preview 2.0.0-0"), "{report}");
        assert!(report.contains("OS: Test OS"), "{report}");
        assert!(report.contains("Events: 4"), "{report}");
        assert!(report.contains("  cast_started: 1\n"), "{report}");
        assert!(report.contains("  socket_lost: 1\n"), "{report}");
        assert!(report.contains("  reconnect: 1\n"), "{report}");
        assert!(report.contains("  cast_stopped: 1\n"), "{report}");
        assert!(report.contains("  reattach: 0\n"), "{report}");
        assert!(!report.contains("Old"), "older than 7 days: {report}");
        let started = report.find("by desktop on \"Living room\"").expect(&report);
        let lost = report.find("socket_lost\n").expect(&report);
        let stopped = report.find("reason left_playing").expect(&report);
        assert!(started < lost && lost < stopped, "{report}");
        assert!(
            report.contains("2025-11-22T12:00:00Z  cast_started"),
            "{report}"
        );

        let empty = report_text(&[], NOW, &header());
        assert!(
            empty.contains("No cast events in the last 7 days."),
            "{empty}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Spec §5.7: no UUID, JWT-shaped text, `Bearer`, IPv4 address or `countryCode=` in
    /// a file holding every event kind, or in its report.
    #[test]
    fn the_file_and_the_report_carry_nothing_secret_shaped() {
        let dir = temp_dir("log-scrub");
        let path = dir.join("cast.jsonl");
        let (log, at) = log_at(&path, NOW, MAX_BYTES);
        for (n, event) in every_event().into_iter().enumerate() {
            at.store(NOW + n as i64, Ordering::SeqCst);
            log.record(event);
        }
        for reason in [
            StopReason::User,
            StopReason::Phone,
            StopReason::Quit,
            StopReason::Exit,
            StopReason::DeviceEnded,
            StopReason::Switched,
            StopReason::ToPc,
            StopReason::SignedOut,
            StopReason::ServerError,
            StopReason::LoadFailed,
            StopReason::CertificateRejected,
            StopReason::ConnectChanged,
        ] {
            log.record(CastEvent::stopped(reason));
        }
        for found in [
            ReattachFound::Playing,
            ReattachFound::Stopped,
            ReattachFound::Gone,
            ReattachFound::Unknown,
        ] {
            log.record(CastEvent::Reattach {
                found,
                progress_ms: 0,
                since_quit_s: 0,
            });
        }
        let entries = log.entries();
        let kinds: std::collections::HashSet<&str> =
            entries.iter().map(|e| e.event.kind()).collect();
        assert_eq!(kinds.len(), KINDS.len(), "every kind is in the file");
        let file = std::fs::read_to_string(&path).unwrap();
        let report = log.report_with(&header());
        for text in [&file, &report] {
            assert_scrubbed(text);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn assert_scrubbed(text: &str) {
        assert!(!has_uuid(text), "UUID in {text}");
        assert!(!text.contains("eyJ"), "JWT-shaped text in {text}");
        assert!(
            !text.to_ascii_lowercase().contains("bearer"),
            "Bearer in {text}"
        );
        assert!(!has_ipv4(text), "IPv4 in {text}");
        assert!(!text.contains("countryCode="), "countryCode in {text}");
    }

    fn has_uuid(text: &str) -> bool {
        let bytes = text.as_bytes();
        let groups = [8, 4, 4, 4, 12];
        (0..bytes.len()).any(|start| {
            let mut at = start;
            groups.iter().enumerate().all(|(i, &len)| {
                let run = bytes.get(at..at + len);
                let ok = run.is_some_and(|r| r.iter().all(u8::is_ascii_hexdigit));
                at += len;
                let dash = i == groups.len() - 1 || bytes.get(at) == Some(&b'-');
                at += 1;
                ok && dash
            })
        })
    }

    fn has_ipv4(text: &str) -> bool {
        text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .any(|run| {
                let parts: Vec<&str> = run.split('.').collect();
                parts.len() >= 4
                    && parts.windows(4).any(|w| {
                        w.iter().all(|p| {
                            !p.is_empty()
                                && p.len() <= 3
                                && p.parse::<u16>().is_ok_and(|n| n <= 255)
                        })
                    })
            })
    }

    #[test]
    fn the_scrub_checks_find_what_they_look_for() {
        assert!(has_uuid("id 11111111-2222-3333-4444-555555555555 x"));
        assert!(!has_uuid("2025-11-28T12:00:00Z"));
        assert!(has_ipv4("at 192.168.1.40:2019"));
        assert!(!has_ipv4("version 2.0.0-0, 61000 ms"));
    }

    #[test]
    fn device_names_are_cleaned_on_record() {
        let dir = temp_dir("log-names");
        let path = dir.join("cast.jsonl");
        let (log, _) = log_at(&path, NOW, MAX_BYTES);
        log.record(CastEvent::CastStarted {
            by: StartedBy::Desktop,
            device: "Living\nroom".into(),
        });
        assert_eq!(
            log.entries()[0].event,
            CastEvent::CastStarted {
                by: StartedBy::Desktop,
                device: "Living room".into()
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn next_state_maps_the_device_states() {
        assert_eq!(
            NextState::from(oxitide_connect::PlayerState::Playing),
            NextState::Playing
        );
        assert_eq!(
            NextState::from(oxitide_connect::PlayerState::Unknown),
            NextState::Unknown
        );
    }
}
