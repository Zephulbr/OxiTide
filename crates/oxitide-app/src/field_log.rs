//! The Preview field log (plan `docs/superpowers/plans/2026-11-30-v2-preview-field-log.md`).
//!
//! Preview builds keep a local, low-cost record of how the app behaves in
//! daily use: startup milestones, every audio milestone (time to first sound,
//! gaps, underruns), a once-a-minute resource sample, warnings and errors, and
//! what the UI reports (long frames, script errors, slow or failed commands).
//! "Mark a problem" pins a moment, so a note the owner writes can be matched
//! with the rows around it; `scripts/field/report.mjs` reads it all back.
//!
//! Rows are JSON lines, one file per UTC day under `<logs>/field/` (FL-D2).
//! Producers only build a row and send it on a channel; one thread writes,
//! flushes and takes the minute sample, so nothing here blocks a playback
//! thread (FL-D3), and an idle app wakes once a minute for it (FL-D4).
//! Off in release builds, during perf sessions, and with `OXITIDE_FIELD_LOG=0`
//! (FL-D1). Nothing leaves the machine (FL-D7).

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oxitide_audio::perf::AudioPerfEvent;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// `OXITIDE_FIELD_LOG=0` turns the field log off for one launch.
pub const ENV: &str = "OXITIDE_FIELD_LOG";
/// Name of the folder under the logs directory.
pub const DIR_NAME: &str = "field";
const SAMPLE_EVERY: Duration = Duration::from_secs(60);
/// Daily files kept, today's included.
const DAYS_KEPT: u128 = 14;
const MAX_DAY_BYTES: u64 = 32 * 1024 * 1024;
/// Longest text kept from any one message, in characters.
const MAX_TEXT: usize = 1000;
/// WARN/ERROR rows written per minute; the rest are only counted.
const LOG_ROWS_PER_MINUTE: u32 = 60;
/// Rows accepted from one UI batch.
const MAX_UI_BATCH: usize = 200;
/// A play command pairs with the first PCM only this long after it.
const TTFS_WINDOW: Duration = Duration::from_secs(30);
/// How long the exit row may wait for the writer.
const EXIT_WAIT: Duration = Duration::from_millis(500);
const DAY_MS: u128 = 86_400_000;

/// The kinds the UI may send, and the fields kept from them.
const UI_KINDS: &[&str] = &[
    "route",
    "long_frame",
    "js_error",
    "rejection",
    "invoke_slow",
    "invoke_error",
];
const UI_TEXT_FIELDS: &[&str] = &["route", "script", "message", "source", "stack", "command"];
const UI_NUMBER_FIELDS: &[&str] = &["ms", "blocking_ms", "count"];
/// Where a marker can come from.
const MARKER_SOURCES: &[&str] = &["tray", "shortcut", "settings"];

static FIELD: OnceLock<FieldLog> = OnceLock::new();

/// Builds the context object: `true` asks for the marker's detail (track,
/// position, stream), `false` for the sample's short form.
type ContextFn = Box<dyn Fn(bool) -> Value + Send + Sync>;

/// The running field log: a channel to the writer thread plus the state the
/// producers share with it.
pub struct FieldLog {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
}

struct Shared {
    session: String,
    dir: PathBuf,
    process_start_unix_ms: u128,
    ipc_events: AtomicU64,
    ipc_bytes: AtomicU64,
    warns: AtomicU64,
    errors: AtomicU64,
    markers: AtomicU64,
    play_pending: Mutex<Option<Instant>>,
    /// `(minute, rows written in it, rows dropped in it)` for WARN/ERROR rows.
    log_budget: Mutex<(u128, u32, u32)>,
    context: OnceLock<ContextFn>,
}

enum Msg {
    Row(Value),
    /// Written past the daily cap: markers are what the owner asked to keep.
    Keep(Value),
    /// A marker: the writer adds a memory sample before writing it, so the
    /// caller (the tray runs on the main thread) never walks the process list.
    Marker(Map<String, Value>),
    Flush(Sender<()>),
}

#[derive(Debug, Clone, Copy)]
struct Limits {
    max_day_bytes: u64,
    sample_every: Duration,
}

/// What Settings shows: whether the field log runs and where it writes.
#[derive(Debug, Clone, Serialize)]
pub struct FieldLogStatus {
    pub active: bool,
    pub dir: String,
}

impl FieldLog {
    fn start(dir: PathBuf, limits: Limits) -> std::io::Result<FieldLog> {
        std::fs::create_dir_all(&dir)?;
        prune(&dir, now_unix_ms());
        let process_start_unix_ms =
            crate::perf::process_creation_unix_ms().unwrap_or_else(now_unix_ms);
        let shared = Arc::new(Shared {
            session: format!("{}-{}", std::process::id(), process_start_unix_ms / 1000),
            dir: dir.clone(),
            process_start_unix_ms,
            ipc_events: AtomicU64::new(0),
            ipc_bytes: AtomicU64::new(0),
            warns: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            markers: AtomicU64::new(0),
            play_pending: Mutex::new(None),
            log_budget: Mutex::new((0, 0, 0)),
            context: OnceLock::new(),
        });
        let (tx, rx) = mpsc::channel();
        let file = DayFile::new(dir, limits.max_day_bytes);
        std::thread::Builder::new()
            .name("oxitide-field".into())
            .spawn({
                let shared = shared.clone();
                move || run(rx, &shared, file, limits.sample_every)
            })?;
        let field = FieldLog { tx, shared };
        let mut row = field.shared.row("session");
        row.insert("version".into(), env!("CARGO_PKG_VERSION").into());
        row.insert("debug".into(), cfg!(debug_assertions).into());
        row.insert("os".into(), std::env::consts::OS.into());
        row.insert("pid".into(), std::process::id().into());
        row.insert("identity".into(), crate::identity::PRODUCT_NAME.into());
        row.insert(
            "process_start".into(),
            json!(field.shared.process_start_unix_ms),
        );
        field.send(Msg::Keep(Value::Object(row)));
        Ok(field)
    }

    fn send(&self, msg: Msg) {
        // The writer only stops with the process; a failed send loses one row.
        let _ = self.tx.send(msg);
    }

    fn row(&self, row: Map<String, Value>) {
        self.send(Msg::Row(Value::Object(row)));
    }

    fn mark(&self, name: &str) {
        let mut row = self.shared.row("mark");
        row.insert("name".into(), name.into());
        let since = now_unix_ms().saturating_sub(self.shared.process_start_unix_ms);
        row.insert("since_start_ms".into(), json!(since));
        self.row(row);
    }

    fn note_play_command(&self) {
        *self.shared.play_pending.lock().unwrap() = Some(Instant::now());
    }

    fn audio_event(&self, event: &AudioPerfEvent) {
        if let AudioPerfEvent::FirstPcm { track_id } = event {
            let pending = self.shared.play_pending.lock().unwrap().take();
            if let Some(started) = pending.filter(|s| s.elapsed() <= TTFS_WINDOW) {
                let mut row = self.shared.row("ttfs");
                row.insert("ms".into(), json!(started.elapsed().as_millis()));
                row.insert("track".into(), json!(track_id));
                self.row(row);
            }
        }
        let (name, track, gap_ms, count) = crate::perf::audio_fields(event);
        let mut row = self.shared.row("audio");
        row.insert("event".into(), name.into());
        row.insert("track".into(), json!(track));
        if let Some(gap_ms) = gap_ms {
            row.insert("gap_ms".into(), gap_ms.into());
        }
        if let Some(count) = count {
            row.insert("count".into(), count.into());
        }
        self.row(row);
    }

    fn note_ipc_event(&self, bytes: usize) {
        self.shared.ipc_events.fetch_add(1, Ordering::Relaxed);
        self.shared
            .ipc_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// One WARN or ERROR event from the tracing layer: always counted,
    /// written while the minute's budget lasts. A known harmless warning is
    /// neither (see [`harmless`]).
    fn log_event(&self, error: bool, target: &str, text: &str) {
        if !error && harmless(target, text) {
            return;
        }
        let counter = if error {
            &self.shared.errors
        } else {
            &self.shared.warns
        };
        counter.fetch_add(1, Ordering::Relaxed);
        let now = now_unix_ms();
        let dropped_before = {
            let mut budget = self.shared.log_budget.lock().unwrap();
            let minute = now / 60_000;
            let mut dropped_before = 0;
            if budget.0 != minute {
                dropped_before = budget.2;
                *budget = (minute, 0, 0);
            }
            if budget.1 >= LOG_ROWS_PER_MINUTE {
                budget.2 += 1;
                return;
            }
            budget.1 += 1;
            dropped_before
        };
        let mut row = self.shared.row("log");
        row.insert("level".into(), if error { "ERROR" } else { "WARN" }.into());
        row.insert("target".into(), target.into());
        row.insert("message".into(), clean(text).into());
        if dropped_before > 0 {
            row.insert("dropped_before".into(), dropped_before.into());
        }
        self.row(row);
    }

    /// Rows from the UI (`field_ui_events`): only the known kinds and fields,
    /// text redacted and capped; returns how many were kept.
    fn ui_events(&self, events: &[Value]) -> usize {
        let mut kept = 0;
        for event in events.iter().take(MAX_UI_BATCH) {
            if let Some(row) = self.shared.ui_row(event) {
                self.row(row);
                kept += 1;
            }
        }
        kept
    }

    /// Pin this moment (FL-D6): the marker row is written at once, past the
    /// daily cap, with the playback context; the text log gets a matching
    /// line. Returns the marker's id for `marker_note`.
    fn begin_marker(&self, source: &str, route: Option<&str>) -> u64 {
        let id = self.shared.markers.fetch_add(1, Ordering::Relaxed) + 1;
        let source = if MARKER_SOURCES.contains(&source) {
            source
        } else {
            "other"
        };
        let mut row = self.shared.row("marker");
        row.insert("id".into(), id.into());
        row.insert("source".into(), source.into());
        if let Some(route) = route {
            row.insert("route".into(), clean(route).into());
        }
        if let Some(context) = self.shared.context.get() {
            row.insert("ctx".into(), context(true));
        }
        self.send(Msg::Marker(row));
        tracing::info!(marker = id, source, "field log: problem marked");
        id
    }

    fn marker_note(&self, id: u64, note: &str) {
        let mut row = self.shared.row("marker_note");
        row.insert("id".into(), id.into());
        // The owner's own words: capped, not redacted.
        row.insert("note".into(), truncate(note.trim()).into());
        self.send(Msg::Keep(Value::Object(row)));
    }

    /// Write the exit row and wait (briefly) until it is on disk: a session
    /// without one ended in a crash or a kill.
    fn finish(&self) {
        self.send(Msg::Keep(Value::Object(self.shared.row("exit"))));
        self.flush(EXIT_WAIT);
    }

    fn flush(&self, wait: Duration) -> bool {
        let (ack, done) = mpsc::channel();
        self.send(Msg::Flush(ack));
        done.recv_timeout(wait).is_ok()
    }
}

impl Shared {
    fn row(&self, kind: &str) -> Map<String, Value> {
        self.row_at(now_unix_ms(), kind)
    }

    fn row_at(&self, t: u128, kind: &str) -> Map<String, Value> {
        let mut row = Map::new();
        row.insert("t".into(), json!(t));
        row.insert("s".into(), self.session.clone().into());
        row.insert("kind".into(), kind.into());
        row
    }

    fn ui_row(&self, event: &Value) -> Option<Map<String, Value>> {
        let object = event.as_object()?;
        let kind = object.get("kind")?.as_str()?;
        if !UI_KINDS.contains(&kind) {
            return None;
        }
        let now = now_unix_ms();
        // The UI's own time when it is sane: a buffered row is up to 15 s old.
        let t = object
            .get("at")
            .and_then(Value::as_u64)
            .map(u128::from)
            .filter(|t| t.abs_diff(now) < DAY_MS)
            .unwrap_or(now);
        let mut row = self.row_at(t, kind);
        for key in UI_TEXT_FIELDS {
            if let Some(text) = object.get(*key).and_then(Value::as_str) {
                row.insert((*key).into(), clean(text).into());
            }
        }
        for key in UI_NUMBER_FIELDS {
            if let Some(n) = object
                .get(*key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.0)
            {
                row.insert((*key).into(), json!(n.round() as u64));
            }
        }
        Some(row)
    }

    /// The minute sample: the process tree's memory and CPU, the desktop IPC
    /// and problem counters (all cumulative), and the context.
    fn sample(&self) -> Value {
        let mut row = self.row("sample");
        insert_process_rows(&mut row, &crate::perf::process_memory_rows(), true);
        row.insert(
            "ipc_events".into(),
            self.ipc_events.load(Ordering::Relaxed).into(),
        );
        row.insert(
            "ipc_bytes".into(),
            self.ipc_bytes.load(Ordering::Relaxed).into(),
        );
        row.insert("warns".into(), self.warns.load(Ordering::Relaxed).into());
        row.insert("errors".into(), self.errors.load(Ordering::Relaxed).into());
        if let Some(context) = self.context.get() {
            row.insert("ctx".into(), context(false));
        }
        Value::Object(row)
    }
}

/// Memory (and, for samples, CPU) of the app's process tree into `row`.
fn insert_process_rows(
    row: &mut Map<String, Value>,
    processes: &[crate::perf::ProcessSample],
    cpu: bool,
) {
    if processes.is_empty() {
        return;
    }
    let mem: u64 = processes.iter().map(|p| p.mb).sum();
    let private: Option<u64> = processes.iter().map(|p| p.private_mb).sum();
    row.insert("mem_mb".into(), mem.into());
    row.insert("private_mb".into(), json!(private));
    if !cpu {
        return;
    }
    let (app, web): (Vec<_>, Vec<_>) = processes.iter().partition(|p| p.is_self);
    let sum = |list: &[&crate::perf::ProcessSample], cycles: bool| -> Option<u64> {
        list.iter()
            .map(|p| if cycles { p.cpu_cycle_ms } else { p.cpu_ms })
            .sum()
    };
    row.insert("app_cpu_ms".into(), json!(sum(&app, false)));
    row.insert("web_cpu_ms".into(), json!(sum(&web, false)));
    row.insert("app_cycle_ms".into(), json!(sum(&app, true)));
    row.insert("web_cycle_ms".into(), json!(sum(&web, true)));
    row.insert("procs".into(), processes.len().into());
    // Counts now, and I/O bytes so far, for the app and for the webview
    // processes apart: a webview process that restarts resets its share.
    type Pick = fn(&crate::perf::ProcessSample) -> Option<u64>;
    let fields: [(&str, Pick); 5] = [
        ("threads", |p| p.threads),
        ("handles", |p| p.handles),
        ("io_read", |p| p.io_read_bytes),
        ("io_write", |p| p.io_write_bytes),
        ("io_other", |p| p.io_other_bytes),
    ];
    for (name, pick) in fields {
        for (part, list) in [("app", &app), ("web", &web)] {
            let total: Option<u64> = list.iter().map(|p| pick(p)).sum();
            if let Some(total) = total {
                row.insert(format!("{part}_{name}"), total.into());
            }
        }
    }
}

fn run(rx: Receiver<Msg>, shared: &Shared, mut file: DayFile, sample_every: Duration) {
    let mut next_sample = Instant::now() + sample_every;
    loop {
        let wait = next_sample.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(Msg::Row(row)) => file.write(&row, false),
            Ok(Msg::Keep(row)) => file.write(&row, true),
            Ok(Msg::Marker(mut row)) => {
                insert_process_rows(&mut row, &crate::perf::process_memory_rows(), false);
                file.write(&Value::Object(row), true);
            }
            Ok(Msg::Flush(ack)) => {
                let _ = ack.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                file.write(&shared.sample(), false);
                next_sample = Instant::now() + sample_every;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Today's file: reopened when a row's UTC day changes, closed to all but
/// kept rows once it passes the cap.
struct DayFile {
    dir: PathBuf,
    max_bytes: u64,
    day: String,
    out: Option<BufWriter<File>>,
    bytes: u64,
    capped: bool,
}

impl DayFile {
    fn new(dir: PathBuf, max_bytes: u64) -> Self {
        DayFile {
            dir,
            max_bytes,
            day: String::new(),
            out: None,
            bytes: 0,
            capped: false,
        }
    }

    fn open(&mut self, day: String) {
        let path = self.dir.join(file_name(&day));
        self.out = match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => {
                self.bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
                Some(BufWriter::new(file))
            }
            Err(e) => {
                // Never `tracing`: the field layer would feed this back here.
                eprintln!("field log: cannot open {}: {e}", path.display());
                None
            }
        };
        self.capped = self.bytes >= self.max_bytes;
        self.day = day;
    }

    fn write(&mut self, row: &Value, keep: bool) {
        let t = row
            .get("t")
            .and_then(Value::as_u64)
            .map(u128::from)
            .unwrap_or_else(now_unix_ms);
        let day = utc_day(t);
        if day != self.day || self.out.is_none() {
            self.open(day);
        }
        if self.capped && !keep {
            return;
        }
        let mut line = row.to_string();
        line.push('\n');
        if !keep && self.bytes + line.len() as u64 > self.max_bytes {
            self.capped = true;
            let session = row.get("s").cloned().unwrap_or(Value::Null);
            let capped =
                json!({ "t": t as u64, "s": session, "kind": "capped", "bytes": self.bytes });
            self.write_line(&format!("{capped}\n"));
            return;
        }
        self.write_line(&line);
    }

    fn write_line(&mut self, line: &str) {
        let Some(out) = self.out.as_mut() else {
            return;
        };
        match out.write_all(line.as_bytes()).and_then(|()| out.flush()) {
            Ok(()) => self.bytes += line.len() as u64,
            Err(e) => eprintln!("field log: write failed: {e}"),
        }
    }
}

fn file_name(day: &str) -> String {
    format!("{DIR_NAME}-{day}.jsonl")
}

/// Delete daily files older than [`DAYS_KEPT`] days (today included).
fn prune(dir: &Path, now_ms: u128) {
    let oldest_kept = utc_day(now_ms.saturating_sub((DAYS_KEPT - 1) * DAY_MS));
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(day) = name
            .strip_prefix(&format!("{DIR_NAME}-"))
            .and_then(|rest| rest.strip_suffix(".jsonl"))
        else {
            continue;
        };
        if is_day(day) && day < oldest_kept.as_str() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `YYYY-MM-DD`, digits where expected.
fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.char_indices().all(|(i, c)| match i {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        })
}

/// The UTC calendar day of a unix time in ms, as `YYYY-MM-DD`.
fn utc_day(unix_ms: u128) -> String {
    let (y, m, d) = civil_from_days((unix_ms / DAY_MS) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Redacted (URL queries, tokens, the home directory) and capped.
fn clean(text: &str) -> String {
    let home = crate::diagnostics::home_dir();
    truncate(&crate::diagnostics::redact(text, home.as_deref()))
}

fn truncate(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn now_unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Tracks analysed (or failed) at the last sample; `u64::MAX` before the first.
static ANALYSED_AT_SAMPLE: AtomicU64 = AtomicU64::new(u64::MAX);

/// Whether the audio analysis worked during the minute a sample closes: it
/// runs now, or finished tracks since the last sample. `running` alone is an
/// instant, false between two tracks, which left minutes of analysis untagged
/// (2026-12-16 review). `last` holds the count at the last sample; markers
/// read it without moving it.
fn analysis_busy(last: &AtomicU64, running: bool, done: u64, sample: bool) -> bool {
    let before = if sample {
        last.swap(done, Ordering::Relaxed)
    } else {
        last.load(Ordering::Relaxed)
    };
    running || (before != u64::MAX && done > before)
}

/// Seconds since the last keyboard or mouse input anywhere on the desktop, so
/// the report can tell a visible window someone uses from one left alone
/// (hover and scrolling cost the webview CPU that an idle page does not).
#[cfg(windows)]
fn input_idle_s() -> Option<u64> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a live local with `cbSize` set, as the call requires.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return None;
    }
    // SAFETY: no arguments; both counts are milliseconds since boot that wrap
    // together every 49.7 days, so the wrapping difference is the idle time.
    let now = unsafe { GetTickCount() };
    Some(u64::from(now.wrapping_sub(info.dwTime)) / 1000)
}

#[cfg(not(windows))]
fn input_idle_s() -> Option<u64> {
    None
}

/// The context the sample and markers carry: window visibility, playback
/// status and output, and for markers the track, position and stream.
fn context(app: &tauri::AppHandle, detail: bool) -> Value {
    use tauri::Manager;
    let mut ctx = Map::new();
    ctx.insert(
        "hidden".into(),
        crate::position_feed::window_hidden().into(),
    );
    if let Some(idle) = input_idle_s() {
        ctx.insert("input_idle_s".into(), idle.into());
    }
    let state = app.state::<crate::state::AppState>();
    // Background work the CPU of this minute may belong to.
    if let Some(local) = state.sources.local() {
        let mut busy = Vec::new();
        if !matches!(
            oxitide_core::Source::activity(&*local),
            oxitide_core::SourceActivity::None
        ) {
            busy.push("library_scan");
        }
        if let Some(status) = local.analysis().map(|analysis| analysis.status()) {
            let done = status.analysed + status.failed;
            if analysis_busy(&ANALYSED_AT_SAMPLE, status.running, done, !detail) {
                busy.push("analysis");
            }
        }
        if !busy.is_empty() {
            ctx.insert("busy".into(), json!(busy));
        }
    }
    let Some(player) = state.player() else {
        ctx.insert("status".into(), "no_player".into());
        return Value::Object(ctx);
    };
    let state = player.engine.state();
    let status = if state.buffering {
        "buffering"
    } else if state.playing {
        "playing"
    } else if state.current.is_some() {
        "paused"
    } else {
        "idle"
    };
    ctx.insert("status".into(), status.into());
    ctx.insert(
        "output".into(),
        format!("{:?}", state.output_mode).to_lowercase().into(),
    );
    ctx.insert("bit_perfect".into(), state.bit_perfect.into());
    if detail {
        if let Some(current) = &state.current {
            ctx.insert("track".into(), json!(current.track_id));
        }
        ctx.insert("position_ms".into(), state.position_ms.into());
        ctx.insert("duration_ms".into(), state.duration_ms.into());
        ctx.insert("queue_len".into(), state.queue.len().into());
        ctx.insert("stream".into(), json!(state.stream));
        ctx.insert("dsp".into(), json!(state.dsp_stages));
        ctx.insert("crossfade_ms".into(), state.crossfade_ms.into());
        ctx.insert("underruns".into(), player.engine.underrun_count().into());
    }
    Value::Object(ctx)
}

// ---- The process-wide log -------------------------------------------------

/// Start the field log when this build keeps one (FL-D1). Before
/// `init_logging`, after `perf::install`: a perf session turns it off.
pub fn install() -> bool {
    if !crate::identity::FIELD_LOG || crate::perf::session().is_some() {
        return false;
    }
    if std::env::var(ENV).is_ok_and(|value| value.trim() == "0") {
        return false;
    }
    let Some(dir) = field_dir() else {
        return false;
    };
    let limits = Limits {
        max_day_bytes: MAX_DAY_BYTES,
        sample_every: SAMPLE_EVERY,
    };
    match FieldLog::start(dir, limits) {
        Ok(field) => FIELD.set(field).is_ok(),
        Err(e) => {
            eprintln!("field log disabled: {e}");
            false
        }
    }
}

fn field_dir() -> Option<PathBuf> {
    crate::config::logs_dir().map(|dir| dir.join(DIR_NAME))
}

/// Give the sampler and markers their context, and start the disk-usage
/// rows; called once in `setup`.
pub fn set_app(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(field) = FIELD.get() {
        let context_app = app.clone();
        let _ = field
            .shared
            .context
            .set(Box::new(move |detail| context(&context_app, detail)));
        let cache = app
            .state::<crate::state::AppState>()
            .cache()
            .map(|cache| cache.dir().to_path_buf());
        let dirs = DiskDirs {
            cache,
            data: crate::config::data_root(),
            logs: crate::config::logs_dir(),
        };
        let _ = std::thread::Builder::new()
            .name("oxitide-field-disk".into())
            .spawn(move || loop {
                std::thread::sleep(DISK_FIRST);
                if let Some(field) = FIELD.get() {
                    field.row(dirs.row(&field.shared));
                }
                std::thread::sleep(DISK_EVERY.saturating_sub(DISK_FIRST));
            });
    }
}

/// The second launch of the app focused this one (the single-instance
/// handoff): the other process ends during its startup without an exit
/// row, and the report pairs it with this row instead of calling it a crash.
pub fn note_second_launch() {
    if let Some(field) = FIELD.get() {
        field.row(field.shared.row("second_launch"));
    }
}

/// First disk-usage row this long after setup (off the startup path), then
/// every `DISK_EVERY`.
const DISK_FIRST: Duration = Duration::from_secs(120);
const DISK_EVERY: Duration = Duration::from_secs(6 * 3600);

/// The folders the `disk` row measures.
struct DiskDirs {
    /// The audio cache (the configured folder, or the default one).
    cache: Option<PathBuf>,
    /// Everything the app keeps: config, databases, backups, logs (and the
    /// cache when it is the default one, inside it).
    data: Option<PathBuf>,
    logs: Option<PathBuf>,
}

impl DiskDirs {
    /// `cache`, `data` and `logs` as measured (`data` holds the other two when
    /// they are the default folders), and `own`: `data` without the cache and
    /// logs folders, the app's own files (the report reads this one).
    fn row(&self, shared: &Shared) -> Map<String, Value> {
        let mut row = shared.row("disk");
        let mut put = |name: &str, (bytes, files): (u64, u64)| {
            row.insert(format!("{name}_mb"), (bytes / (1024 * 1024)).into());
            row.insert(format!("{name}_files"), files.into());
        };
        for (name, dir) in [
            ("cache", &self.cache),
            ("data", &self.data),
            ("logs", &self.logs),
        ] {
            if let Some(dir) = dir {
                put(name, dir_size(dir));
            }
        }
        if let Some(data) = &self.data {
            let skip: Vec<&Path> = [&self.cache, &self.logs]
                .into_iter()
                .flatten()
                .map(PathBuf::as_path)
                .collect();
            put("own", dir_size_without(data, &skip));
        }
        row
    }
}

/// Bytes and files under `dir`, links not followed; unreadable parts count
/// as nothing.
fn dir_size(dir: &Path) -> (u64, u64) {
    dir_size_without(dir, &[])
}

/// [`dir_size`] without the folders in `skip` (and what is under them).
fn dir_size_without(dir: &Path, skip: &[&Path]) -> (u64, u64) {
    let mut bytes = 0;
    let mut files = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                let path = entry.path();
                if !skip.contains(&path.as_path()) {
                    stack.push(path);
                }
            } else if meta.is_file() {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    (bytes, files)
}

pub fn active() -> bool {
    FIELD.get().is_some()
}

pub fn status() -> FieldLogStatus {
    match FIELD.get() {
        Some(field) => FieldLogStatus {
            active: true,
            dir: field.shared.dir.display().to_string(),
        },
        None => FieldLogStatus {
            active: false,
            dir: String::new(),
        },
    }
}

pub fn mark(name: &str) {
    if let Some(field) = FIELD.get() {
        field.mark(name);
    }
}

pub fn note_play_command() {
    if let Some(field) = FIELD.get() {
        field.note_play_command();
    }
}

pub fn audio_event(event: &AudioPerfEvent) {
    if let Some(field) = FIELD.get() {
        field.audio_event(event);
    }
}

pub fn note_ipc_event(bytes: usize) {
    if let Some(field) = FIELD.get() {
        field.note_ipc_event(bytes);
    }
}

pub fn ui_events(events: &[Value]) -> usize {
    FIELD.get().map_or(0, |field| field.ui_events(events))
}

pub fn begin_marker(source: &str, route: Option<&str>) -> Option<u64> {
    FIELD.get().map(|field| field.begin_marker(source, route))
}

pub fn marker_note(id: u64, note: &str) {
    if let Some(field) = FIELD.get() {
        field.marker_note(id, note);
    }
}

/// Exit work: the exit row, written before the process ends.
pub fn finish() {
    if let Some(field) = FIELD.get() {
        field.finish();
    }
}

/// Warnings that say nothing is wrong, left out of the field log (the text log
/// keeps them). Symphonia's probe skips the 4 bytes in front of every TIDAL
/// stream's first box: one row per track used the minute's budget and buried
/// the warnings that matter (2026-12-16 review: 1,750 rows in two weeks).
fn harmless(target: &str, text: &str) -> bool {
    target == "symphonia_core::formats::probe"
        && text.starts_with("skipped ")
        && text.contains(" bytes of junk at ")
}

/// The tracing layer: counts every WARN/ERROR event and writes it as a `log`
/// row (rate-limited), so problems sit on the same timeline as the rest.
pub struct FieldLayer;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for FieldLayer {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let level = *event.metadata().level();
        // `Level` orders by verbosity: INFO, DEBUG and TRACE are above WARN.
        if level > tracing::Level::WARN {
            return;
        }
        let Some(field) = FIELD.get() else {
            return;
        };
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let target = visitor
            .log_target
            .take()
            .unwrap_or_else(|| event.metadata().target().to_string());
        field.log_event(level == tracing::Level::ERROR, &target, &visitor.text());
    }
}

/// The event's message followed by its other fields as ` key=value`.
///
/// Events bridged from the `log` crate (symphonia, lofty) arrive with target
/// `log` and their origin in `log.*` fields: the target is taken from
/// `log.target`, and the module, file and line are dropped. The file is a
/// build machine's path, which split one warning into a group per build.
#[derive(Default)]
struct MessageVisitor {
    message: String,
    fields: String,
    log_target: Option<String>,
}

impl MessageVisitor {
    fn text(self) -> String {
        format!("{}{}", self.message, self.fields)
    }

    /// Takes the bridged `log.*` fields; true when `name` was one.
    fn bridged(&mut self, name: &str, value: impl std::fmt::Display) -> bool {
        match name {
            "log.target" => {
                self.log_target = Some(value.to_string());
                true
            }
            "log.module_path" | "log.file" | "log.line" => true,
            _ => false,
        }
    }
}

impl tracing::field::Visit for MessageVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else if !self.bridged(field.name(), value) {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if !self.bridged(field.name(), value) {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else if !self.bridged(field.name(), format_args!("{value:?}")) {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_core::TrackRef;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxitide-field-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn start(dir: &Path, max_day_bytes: u64) -> FieldLog {
        FieldLog::start(
            dir.to_path_buf(),
            Limits {
                max_day_bytes,
                sample_every: Duration::from_secs(3600),
            },
        )
        .unwrap()
    }

    fn rows(field: &FieldLog) -> Vec<Value> {
        assert!(
            field.flush(Duration::from_secs(5)),
            "the writer did not ack"
        );
        let mut rows = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(&field.shared.dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines() {
                rows.push(serde_json::from_str(line).expect("every line is JSON"));
            }
        }
        rows
    }

    fn of_kind<'a>(rows: &'a [Value], kind: &str) -> Vec<&'a Value> {
        rows.iter().filter(|r| r["kind"] == kind).collect()
    }

    #[test]
    fn utc_days_match_known_dates() {
        assert_eq!(utc_day(0), "1970-01-01");
        // 2026-11-30T23:59:59.999Z and the next millisecond.
        assert_eq!(utc_day(1_796_083_199_999), "2026-11-30");
        assert_eq!(utc_day(1_796_083_200_000), "2026-12-01");
        // A leap day.
        assert_eq!(utc_day(1_709_164_800_000), "2024-02-29");
        assert!(is_day("2026-11-30"));
        assert!(!is_day("2026-1-300"));
        assert!(!is_day("latest-...."));
    }

    #[test]
    fn the_session_row_comes_first_and_every_row_is_stamped() {
        let dir = temp_dir("session");
        let field = start(&dir, MAX_DAY_BYTES);
        field.mark("config_loaded");
        let rows = rows(&field);
        assert_eq!(rows[0]["kind"], "session");
        assert_eq!(rows[0]["version"], env!("CARGO_PKG_VERSION"));
        let mark = of_kind(&rows, "mark")[0];
        assert_eq!(mark["name"], "config_loaded");
        assert!(mark["since_start_ms"].as_u64().is_some());
        for row in &rows {
            assert!(row["t"].as_u64().is_some(), "{row}");
            assert_eq!(row["s"], field.shared.session.as_str());
        }
        let name = file_name(&utc_day(now_unix_ms()));
        assert!(dir.join(name).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn audio_events_and_time_to_first_sound_are_recorded() {
        let dir = temp_dir("audio");
        let field = start(&dir, MAX_DAY_BYTES);
        field.note_play_command();
        field.audio_event(&AudioPerfEvent::FirstPcm {
            track_id: TrackRef::tidal(7),
        });
        field.audio_event(&AudioPerfEvent::Advance {
            track_id: TrackRef::tidal(8),
            gap_ms: 12,
        });
        field.audio_event(&AudioPerfEvent::Underrun {
            track_id: TrackRef::tidal(8),
            count: 3,
        });
        // A first PCM with no play command pending is not a TTFS.
        field.audio_event(&AudioPerfEvent::FirstPcm {
            track_id: TrackRef::tidal(9),
        });
        let rows = rows(&field);
        let ttfs = of_kind(&rows, "ttfs");
        assert_eq!(ttfs.len(), 1);
        assert_eq!(ttfs[0]["track"], "tidal:7");
        let audio = of_kind(&rows, "audio");
        assert_eq!(audio.len(), 4);
        assert_eq!(audio[1]["event"], "advance");
        assert_eq!(audio[1]["gap_ms"], 12);
        assert_eq!(audio[2]["count"], 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn past_the_cap_only_markers_and_notes_are_written() {
        let dir = temp_dir("cap");
        let field = start(&dir, 1_000);
        for i in 0..50 {
            field.mark(&format!("filler-{i}"));
        }
        let id = field.begin_marker("tray", Some("home"));
        field.marker_note(id, "  the queue jumped  ");
        let rows = rows(&field);
        assert_eq!(of_kind(&rows, "capped").len(), 1, "one capped row");
        assert!(of_kind(&rows, "mark").len() < 50);
        let marker = of_kind(&rows, "marker")[0];
        assert_eq!(marker["id"], id);
        assert_eq!(marker["source"], "tray");
        assert_eq!(marker["route"], "home");
        let note = of_kind(&rows, "marker_note")[0];
        assert_eq!(note["note"], "the queue jumped");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn markers_count_up_and_unknown_sources_are_other() {
        let dir = temp_dir("markers");
        let field = start(&dir, MAX_DAY_BYTES);
        assert_eq!(field.begin_marker("shortcut", None), 1);
        assert_eq!(field.begin_marker("<script>", None), 2);
        let rows = rows(&field);
        let markers = of_kind(&rows, "marker");
        assert_eq!(markers[1]["source"], "other");
        if cfg!(any(windows, target_os = "linux")) {
            assert!(markers[0]["mem_mb"].as_u64().is_some_and(|mb| mb > 0));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ui_rows_keep_known_kinds_and_fields_only() {
        let dir = temp_dir("ui");
        let field = start(&dir, MAX_DAY_BYTES);
        let kept = field.ui_events(&[
            json!({
                "kind": "invoke_error",
                "command": "get_album",
                "ms": 812.6,
                "message": "fetch https://api.tidal.com/v1/albums/1?countryCode=SE&token=abc failed",
                "args": { "id": 1 },
            }),
            json!({ "kind": "long_frame", "ms": 240, "route": "album", "script": "x.js:1" }),
            json!({ "kind": "eval", "message": "nope" }),
            json!("not an object"),
            json!({ "kind": "js_error", "message": "x".repeat(5000), "ms": -4 }),
        ]);
        assert_eq!(kept, 3);
        let rows = rows(&field);
        let error = of_kind(&rows, "invoke_error")[0];
        assert_eq!(error["command"], "get_album");
        assert_eq!(error["ms"], 813);
        assert!(error.get("args").is_none(), "arguments are never kept");
        let message = error["message"].as_str().unwrap();
        assert!(!message.contains("countryCode"), "{message}");
        assert!(!message.contains("abc"), "{message}");
        assert_eq!(of_kind(&rows, "long_frame")[0]["route"], "album");
        assert!(of_kind(&rows, "eval").is_empty());
        let js = of_kind(&rows, "js_error")[0];
        assert!(js["message"].as_str().unwrap().chars().count() <= MAX_TEXT + 1);
        assert!(js.get("ms").is_none(), "a negative duration is dropped");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn warn_and_error_rows_are_counted_and_rate_limited() {
        let dir = temp_dir("logs");
        let field = start(&dir, MAX_DAY_BYTES);
        for _ in 0..(LOG_ROWS_PER_MINUTE + 10) {
            field.log_event(
                false,
                "oxitide_tidal::client",
                "GET failed: Bearer secret-token",
            );
        }
        field.log_event(true, "oxitide_app", "boom");
        let rows = rows(&field);
        let logs = of_kind(&rows, "log");
        // Both minutes' budgets can be in play if the loop crosses a minute.
        assert!(logs.len() <= (LOG_ROWS_PER_MINUTE as usize) * 2);
        assert!(!logs[0]["message"]
            .as_str()
            .unwrap()
            .contains("secret-token"));
        assert_eq!(
            field.shared.warns.load(Ordering::Relaxed),
            u64::from(LOG_ROWS_PER_MINUTE) + 10
        );
        assert_eq!(field.shared.errors.load(Ordering::Relaxed), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_probes_junk_warning_is_neither_written_nor_counted() {
        let dir = temp_dir("junk");
        let field = start(&dir, MAX_DAY_BYTES);
        let probe = "symphonia_core::formats::probe";
        field.log_event(false, probe, "skipped 4 bytes of junk at 0");
        // The same words elsewhere, another probe warning, and an error stay.
        field.log_event(
            false,
            "symphonia_bundle_flac::parser",
            "skipped 4 bytes of junk at 0",
        );
        field.log_event(false, probe, "probe reached EOF at 12 bytes");
        field.log_event(true, probe, "skipped 4 bytes of junk at 0");
        let rows = rows(&field);
        assert_eq!(of_kind(&rows, "log").len(), 3);
        assert_eq!(field.shared.warns.load(Ordering::Relaxed), 2);
        assert_eq!(field.shared.errors.load(Ordering::Relaxed), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn analysis_counts_for_the_minute_it_finished_tracks_in() {
        let last = AtomicU64::new(u64::MAX);
        // The first sample has nothing to compare with.
        assert!(!analysis_busy(&last, false, 10, true));
        assert!(analysis_busy(&last, true, 10, true));
        // Between two tracks at the sampling instant, but tracks were done.
        assert!(analysis_busy(&last, false, 14, true));
        assert!(!analysis_busy(&last, false, 14, true));
        // A marker reads without moving the count; fewer (tracks removed) is not work.
        assert!(!analysis_busy(&last, false, 14, false));
        assert!(analysis_busy(&last, false, 15, false));
        assert!(analysis_busy(&last, false, 15, true));
        assert!(!analysis_busy(&last, false, 9, true));
    }

    #[test]
    fn samples_carry_counters_and_the_exit_row_is_flushed() {
        let dir = temp_dir("sample");
        let field = FieldLog::start(
            dir.clone(),
            Limits {
                max_day_bytes: MAX_DAY_BYTES,
                sample_every: Duration::from_millis(50),
            },
        )
        .unwrap();
        field.note_ipc_event(100);
        field.note_ipc_event(20);
        std::thread::sleep(Duration::from_millis(250));
        field.finish();
        let rows = rows(&field);
        let sample = *of_kind(&rows, "sample").last().expect("a sample row");
        assert_eq!(sample["ipc_events"], 2);
        assert_eq!(sample["ipc_bytes"], 120);
        if cfg!(any(windows, target_os = "linux")) {
            assert!(sample["mem_mb"].as_u64().is_some_and(|mb| mb > 0));
            assert!(sample["app_cpu_ms"].as_u64().is_some());
        }
        if cfg!(windows) {
            for key in ["app_threads", "app_handles"] {
                assert!(sample[key].as_u64().is_some_and(|n| n > 0), "{key}");
            }
            for key in ["app_io_read", "app_io_write", "app_io_other"] {
                assert!(sample[key].as_u64().is_some(), "{key}");
            }
        }
        // A later sample may follow it: the timer keeps running.
        assert_eq!(of_kind(&rows, "exit").len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pruning_keeps_two_weeks_and_ignores_other_files() {
        let dir = temp_dir("prune");
        std::fs::create_dir_all(&dir).unwrap();
        let now = 1_796_083_199_999u128; // 2026-11-30
        for day in ["2026-11-01", "2026-11-16", "2026-11-17", "2026-11-30"] {
            std::fs::write(dir.join(file_name(day)), b"{}\n").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), b"keep").unwrap();
        std::fs::write(dir.join("field-latest.jsonl"), b"keep").unwrap();
        prune(&dir, now);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "field-2026-11-17.jsonl",
                "field-2026-11-30.jsonl",
                "field-latest.jsonl",
                "notes.txt"
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rows_land_in_the_file_of_their_own_day() {
        let dir = temp_dir("rollover");
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = DayFile::new(dir.clone(), MAX_DAY_BYTES);
        file.write(&json!({ "t": 1_796_083_199_999u64, "kind": "a" }), false);
        file.write(&json!({ "t": 1_796_083_200_000u64, "kind": "b" }), false);
        let first = std::fs::read_to_string(dir.join(file_name("2026-11-30"))).unwrap();
        let second = std::fs::read_to_string(dir.join(file_name("2026-12-01"))).unwrap();
        assert!(first.contains("\"a\"") && !first.contains("\"b\""));
        assert!(second.contains("\"b\""));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_visitor_joins_the_message_and_its_fields() {
        let mut visitor = MessageVisitor::default();
        visitor.message.push_str("tray transport failed");
        visitor.fields.push_str(" error=\"gone\"");
        assert_eq!(visitor.text(), "tray transport failed error=\"gone\"");
    }

    /// Field log 2026-12-01: symphonia's warnings carried the build machine's
    /// source path, so one warning made a group per build.
    #[test]
    fn bridged_log_events_keep_their_target_and_drop_their_origin() {
        use tracing_subscriber::layer::SubscriberExt;

        type Seen = Arc<Mutex<Vec<(String, String)>>>;
        struct Capture(Seen);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
            fn on_event(
                &self,
                event: &tracing::Event<'_>,
                _ctx: tracing_subscriber::layer::Context<'_, S>,
            ) {
                let mut visitor = MessageVisitor::default();
                event.record(&mut visitor);
                let target = visitor
                    .log_target
                    .take()
                    .unwrap_or_else(|| event.metadata().target().to_string());
                self.0.lock().unwrap().push((target, visitor.text()));
            }
        }

        let seen: Seen = Arc::default();
        let subscriber = tracing_subscriber::registry().with(Capture(seen.clone()));
        tracing::subscriber::with_default(subscriber, || {
            // As tracing-log bridges it: the origin in `log.*` fields.
            tracing::warn!(
                log.target = "symphonia_core::formats::probe",
                log.module_path = "symphonia_core::formats::probe",
                log.file = "C:\\Users\\runneradmin\\probe.rs",
                log.line = 754u64,
                "skipped 4 bytes of junk at 0"
            );
            tracing::warn!(target: "oxitide_app::tray", device = "x", "own event");
        });
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen[0],
            (
                "symphonia_core::formats::probe".to_string(),
                "skipped 4 bytes of junk at 0".to_string()
            )
        );
        assert_eq!(
            seen[1],
            (
                "oxitide_app::tray".to_string(),
                "own event device=x".to_string()
            )
        );
    }

    #[test]
    fn dir_size_counts_nested_files() {
        let dir = temp_dir("disk");
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("one"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("a/b/two"), [0u8; 5]).unwrap();
        assert_eq!(dir_size(&dir), (15, 2));
        assert_eq!(dir_size(&dir.join("missing")), (0, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_disk_rows_own_size_leaves_out_the_cache_and_logs_inside_data() {
        let logs_dir = temp_dir("disk-own-field");
        let field = start(&logs_dir, MAX_DAY_BYTES);
        let data = temp_dir("disk-own");
        std::fs::create_dir_all(data.join("config/cache")).unwrap();
        std::fs::create_dir_all(data.join("logs")).unwrap();
        std::fs::write(data.join("config/config.toml"), [0u8; 3]).unwrap();
        std::fs::write(data.join("config/cache/track"), [0u8; 1000]).unwrap();
        std::fs::write(data.join("logs/today.log"), [0u8; 100]).unwrap();
        let dirs = DiskDirs {
            cache: Some(data.join("config/cache")),
            data: Some(data.clone()),
            logs: Some(data.join("logs")),
        };
        let row = dirs.row(&field.shared);
        assert_eq!(row["data_files"], 3);
        assert_eq!(row["cache_files"], 1);
        assert_eq!(row["logs_files"], 1);
        assert_eq!(row["own_files"], 1);
        assert_eq!(dir_size_without(&data, &[&data.join("logs")]), (1003, 2));
        let _ = std::fs::remove_dir_all(data);
        let _ = std::fs::remove_dir_all(logs_dir);
    }
}
