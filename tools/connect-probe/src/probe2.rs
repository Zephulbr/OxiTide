//! Probe 2 (spec `2026-11-25-oxitide-tidal-connect-design.md` §9; plan
//! `2026-11-28-v2-m6b-connect.md` T54): the device calls the M6b design rests
//! on. The default run takes about 15 minutes and asks nothing of the tester:
//! P1, P2, P3, an 8-minute P5, then P4 on the run's own login. `--long` is
//! the original run: P5 until 30 minutes past the login's expiry, a restart
//! of OxiTide, then P4 on the renewed login.
//!
//! The promises of the first probe hold: OxiTide's login is only read (the
//! long run's restart step lets OxiTide renew it), the device is trusted only
//! through TIDAL's Connect CA, `endSession` and the cloud-queue `DELETE` run
//! on every exit path, and the log is scrubbed.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::awake;
use crate::cast;
use crate::console;
use crate::device::{self, ConnectError, Device, Endpoint, View};
use crate::interrupt;
use crate::log::Log;
use crate::plan::{self, Check, Edit, Mode, Outcome, Report, Seen, Stage};
use crate::tidal::{self, CloudQueue, Login, Session, Track};

pub struct Probe2Options {
    pub device: Option<String>,
    pub tracks: Vec<u64>,
    pub keyring_service: String,
    pub quality: String,
    pub discover_seconds: u64,
    /// The quick default run, or `--long`.
    pub mode: Mode,
    /// Developer overrides for a bench run: P5's check interval and length
    /// (`--p5-every`, `--p5-minutes`), and accepting an unchanged login at
    /// the long run's restart (`--p4-same-login`).
    pub p5_every_s: Option<i64>,
    pub p5_length_s: Option<i64>,
    pub same_login_ok: bool,
}

/// The run was interrupted (Ctrl+C, Ctrl+Break, console closed).
#[derive(Debug)]
struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("interrupted")
    }
}

impl std::error::Error for Interrupted {}

/// Tracks for P5's long queue (one request's worth); it also repeats.
const LONG_QUEUE: usize = tidal::MAX_ITEMS_PER_REQUEST;

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// A verdict from a request's result code and what the device then did.
/// A missing `notifyRequestResult` is noted, not a failure on its own.
fn judge(code: Option<i64>, effect: Result<String, String>) -> Outcome {
    let missing = if code.is_none() {
        "; no notifyRequestResult"
    } else {
        ""
    };
    match (code, effect) {
        (Some(c), effect) if c != 0 => {
            let detail = match effect {
                Ok(d) | Err(d) => d,
            };
            Outcome::Fail(format!("resultCode {c}; {detail}"))
        }
        (_, Err(e)) => Outcome::Fail(format!("{e}{missing}")),
        (_, Ok(d)) => Outcome::Ok(format!("{d}{missing}")),
    }
}

fn short(e: &anyhow::Error) -> String {
    crate::scrub::truncate(&format!("{e:#}"), 300)
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

fn seconds(p: u64) -> String {
    format!("{:.1} s", p as f64 / 1000.0)
}

struct Ctx<'a> {
    log: &'a Log,
    opts: &'a Probe2Options,
    http: reqwest::Client,
    /// The login in use: the first one until the long run's restart (or a
    /// renewal OxiTide happened to make before the quick run's P4), then
    /// OxiTide's renewed one.
    login: Login,
    /// Which login P4 hands the device, for its verdict.
    p4_login_note: String,
    /// The token the device was handed in P1 (P5 runs on it).
    first_token: String,
    /// Every token read so far (scrubbed as `token`, `token-2`, …).
    known_tokens: Vec<String>,
    session: Session,
    endpoint: Endpoint,
    /// `T1`… in order; P1 uses the first eight, P5 all of them.
    tracks: Vec<Track>,
    labels: HashMap<String, String>,
    /// Queue item id -> `q1:T3`.
    item_names: HashMap<String, String>,
    dev: Option<Device<'a>>,
    view: View,
    /// A `startSession` was sent at some point, so cleanup owes the device
    /// an `endSession`.
    session_on_device: bool,
    last_session_id: Option<String>,
    /// Live cloud queues by number; cleanup deletes what is left.
    queues: Vec<(usize, CloudQueue)>,
    start_volume: Option<f64>,
    p5_login_changed: bool,
    report: Report,
}

pub async fn run(log: &Log, opts: &Probe2Options, report: &mut Report) -> Result<()> {
    let login = tidal::load_login_for(&opts.keyring_service, plan::PROBE2_MIN_LOGIN_S)?;
    log.scrubber.add(&login.access_token, "token");
    let now = tidal::unix_now();
    let p5_estimate = plan::p5_length(opts.mode, now, login.expires_at, opts.p5_length_s);
    intro(log, opts, &login, p5_estimate);

    let http = tidal::http();
    let session = tidal::fetch_session(&http, &login.access_token).await?;
    log.scrubber.add(&session.user_id.to_string(), "user-id");
    log.scrubber.add(&session.session_id, "session-id");
    log.line("TIDAL account session OK.");

    let endpoint = device::pick_device(log, opts.device.as_deref(), opts.discover_seconds).await?;
    let tracks = tidal::pick_tracks(
        &http,
        &login.access_token,
        &session.country_code,
        &opts.tracks,
        LONG_QUEUE,
        plan::P1_TRACKS,
    )
    .await?;
    let mut labels = HashMap::new();
    for (i, t) in tracks.iter().enumerate() {
        labels
            .entry(t.id.to_string())
            .or_insert_with(|| plan::label(i));
        if i < plan::P1_TRACKS {
            log.line(format!(
                "  {}: track {} {} - {}",
                plan::label(i),
                t.id,
                t.title,
                t.artists.join(", ")
            ));
        }
    }
    log.line(format!(
        "  ({} tracks in all; P5's long queue uses every one.)",
        tracks.len()
    ));
    if awake::keep_awake() {
        log.line("Asked Windows to keep this PC awake while the probe runs.");
    }

    let mut ctx = Ctx {
        log,
        opts,
        http,
        first_token: login.access_token.clone(),
        known_tokens: vec![login.access_token.clone()],
        login,
        p4_login_note: "same login (no renewal)".into(),
        session,
        endpoint,
        tracks,
        labels,
        item_names: HashMap::new(),
        dev: None,
        view: View::default(),
        session_on_device: false,
        last_session_id: None,
        queues: Vec::new(),
        start_volume: None,
        p5_login_changed: false,
        report: Report::new(opts.mode),
    };
    let result = ctx.stages().await;
    let interrupted = interrupt::is_set() || result.as_ref().is_err_and(|e| e.is::<Interrupted>());
    if interrupted {
        ctx.report.interrupted = true;
        log.line("Interrupted: ending the session on the device and deleting the cloud queues.");
    } else if let Err(e) = &result {
        log.line(format!("ERROR: {e:#}"));
        log.line("Cleaning up: ending the session on the device and deleting the cloud queues.");
    }
    ctx.cleanup(result.is_ok() && !interrupted).await;
    *report = std::mem::take(&mut ctx.report);
    match result {
        Err(e) if e.is::<Interrupted>() => Ok(()),
        // Already logged above; the summary follows.
        Err(_) => bail!("probe 2 stopped early (see the ERROR line above)"),
        Ok(()) => Ok(()),
    }
}

fn intro(log: &Log, opts: &Probe2Options, login: &Login, p5_s: i64) {
    if opts.mode == Mode::Quick {
        let checks = plan::p5_checkpoints(p5_s, plan::p5_every(opts.mode, opts.p5_every_s));
        let total = plan::fmt_min(plan::run_estimate(p5_s));
        log.plain(format!(
            "\n===== Probe 2 =====\n\
             This checks the TIDAL Connect calls OxiTide's casting will rely on. It takes about\n\
             {total}, plays quietly (10 % volume or lower) and needs nothing from you while it runs:\n\
             \x20 P1-P3 (about 5 minutes): queue edits, skipping and seeking, repeat, volume and mute.\n\
             \x20 P5 ({p5}): the device is left playing on its own; the probe looks in on it after\n\
             \x20    {checks}.\n\
             \x20 P4 (about 1 minute): the device is handed OxiTide's login again and skips a track.\n\
             Before you leave it running:\n\
             \x20 - Don't let this PC sleep for the next {total} (Settings > System > Power: sleep\n\
             \x20   \"Never\"). The probe asks Windows to stay awake, but closing a laptop lid or\n\
             \x20   choosing Sleep still sleeps it.\n\
             \x20 - Keep OxiTide closed while the probe runs.\n\
             \x20 - Leave the device on.\n\
             Ctrl+C or closing this window stops the test and cleans up on the device.\n",
            p5 = plan::fmt_min(p5_s),
            checks = plan::list_times(&checks),
        ));
        return;
    }
    let expiry = match login.minutes_left {
        Some(m) => format!("OxiTide's login expires in about {}", plan::fmt_dur(m * 60)),
        None => "OxiTide's login has no expiry time saved".into(),
    };
    log.plain(format!(
        "\n===== Probe 2 =====\n\
         This checks the TIDAL Connect calls OxiTide's casting will rely on. {expiry}.\n\
         It takes about {total} in all:\n\
         \x20 P1-P3 (about 5 minutes): queue edits, skipping and seeking, repeat, volume and mute.\n\
         \x20 P5 (about {p5}): the device is left playing quietly on its own, and the probe\n\
         \x20    looks in on it every {every}, until 30 minutes after the login has expired.\n\
         \x20 Then this window asks you to start OxiTide once (that renews the login) and press Enter.\n\
         \x20 P4 (about 1 minute): the renewed login is handed to the device.\n\
         Before you leave it running:\n\
         \x20 - Turn off sleep for this PC (Settings > System > Power: sleep \"Never\"). The probe\n\
         \x20   asks Windows to stay awake, but closing a laptop lid or choosing Sleep still sleeps it.\n\
         \x20 - Keep OxiTide closed until this window asks you to start it.\n\
         \x20 - Leave the device on, at a volume you can live with: the probe plays at 10 % or lower.\n\
         Ctrl+C or closing this window stops the test and cleans up on the device.\n",
        total = plan::fmt_dur(plan::run_estimate(p5_s)),
        p5 = plan::fmt_dur(p5_s),
        every = plan::fmt_min(plan::p5_every(opts.mode, opts.p5_every_s)),
    ));
}

impl<'a> Ctx<'a> {
    async fn stages(&mut self) -> Result<()> {
        for &stage in plan::stages(self.opts.mode) {
            self.check()?;
            self.log.plain(format!("\n----- {stage:?} -----"));
            match stage {
                Stage::P1 => self.p1().await?,
                Stage::P2 => self.p2().await?,
                Stage::P3 => self.p3().await?,
                Stage::P5 => self.p5().await?,
                Stage::Restart => {
                    if !self.restart().await? {
                        return Ok(());
                    }
                }
                Stage::P4 => {
                    if self.opts.mode == Mode::Quick {
                        self.p4_current_login().await;
                        self.check()?;
                    }
                    self.p4().await?
                }
            }
        }
        Ok(())
    }

    // ----- plumbing -------------------------------------------------------

    fn verdict(&mut self, step: &str, outcome: Outcome) {
        let line = self.report.record(step, outcome);
        self.log.line(line);
    }

    fn check(&self) -> Result<()> {
        if interrupt::is_set() {
            return Err(Interrupted.into());
        }
        if self.dev.as_ref().is_some_and(|d| d.closed) {
            bail!("the device closed the connection");
        }
        Ok(())
    }

    fn dev(&mut self) -> Result<&mut Device<'a>> {
        self.dev
            .as_mut()
            .ok_or_else(|| anyhow!("not connected to the device"))
    }

    async fn observe(&mut self, limit: Duration, done: impl Fn(&View) -> bool) -> Result<()> {
        let Some(dev) = self.dev.as_mut() else {
            bail!("not connected to the device");
        };
        dev.observe(&mut self.view, limit, done).await?;
        self.check()
    }

    /// Sends a command and waits up to `wait` for its result code.
    async fn request(
        &mut self,
        msg: Value,
        describe: &str,
        wait: Duration,
    ) -> Result<(u64, Option<i64>)> {
        let id = self.dev()?.request(msg, describe).await?;
        self.observe(wait, |v| v.result_for(id).is_some()).await?;
        Ok((id, self.view.result_for(id)))
    }

    async fn connect(&mut self, limit: Duration) -> Result<(), ConnectError> {
        let ws = device::connect(self.log, &self.endpoint, limit).await?;
        self.dev = Some(Device::new(self.log, ws));
        self.view = View::default();
        Ok(())
    }

    /// `startSession`; true once `notifySessionStarted` arrived.
    async fn start_session(&mut self, wait: Duration) -> Result<bool> {
        let msg = json!({
            "appId": "tidal",
            "appName": "tidal",
            "command": "startSession",
            "sessionCredential": self.session.user_id.to_string(),
        });
        self.dev()?.send(msg, "startSession").await?;
        self.session_on_device = true;
        let Some(dev) = self.dev.as_mut() else {
            bail!("not connected to the device");
        };
        dev.observe(&mut self.view, wait, |v| v.sessions_started > 0)
            .await?;
        if let Some(id) = &self.view.session_id {
            self.last_session_id = Some(id.clone());
        }
        Ok(self.view.sessions_started > 0)
    }

    /// Drops the socket with no `endSession` and no close frame: the device
    /// is left on its own, as when OxiTide quits with "Leave it playing".
    fn drop_connection(&mut self, why: &str) {
        if let Some(id) = &self.view.session_id {
            self.last_session_id = Some(id.clone());
        }
        if self.dev.take().is_some() {
            self.log.line(format!(
                "{why} ({} repeated status reports were not logged one by one.)",
                self.view.quiet_statuses
            ));
        }
    }

    fn add_queue(&mut self, n: usize, queue: CloudQueue) {
        self.log.scrubber.add(&queue.id, &format!("queue-{n}"));
        self.queues.push((n, queue));
        self.name_items(n);
    }

    /// Names (and, for long ids, scrubs) the items of queue `n` as `qN:T3`.
    fn name_items(&mut self, n: usize) {
        let Some((_, q)) = self.queues.iter().find(|(k, _)| *k == n) else {
            return;
        };
        for item in &q.items {
            let name = format!("q{n}:{}", self.track_label(&item.media_id));
            // Short ids would collide with ordinary numbers in the log.
            if item.id.len() >= 12 {
                self.log.scrubber.add(&item.id, &name);
            }
            self.item_names.insert(item.id.clone(), name);
        }
    }

    fn queue(&self, n: usize) -> Result<&CloudQueue> {
        self.queues
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, q)| q)
            .ok_or_else(|| anyhow!("cloud queue {n} is gone"))
    }

    fn queue_mut(&mut self, n: usize) -> Result<&mut CloudQueue> {
        self.queues
            .iter_mut()
            .find(|(k, _)| *k == n)
            .map(|(_, q)| q)
            .ok_or_else(|| anyhow!("cloud queue {n} is gone"))
    }

    fn track_label(&self, media_id: &str) -> String {
        self.labels
            .get(media_id)
            .cloned()
            .unwrap_or_else(|| format!("track {media_id}"))
    }

    fn track_by_label(&self, label: &str) -> Result<(usize, Track)> {
        let i = label
            .strip_prefix('T')
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
            .filter(|i| *i < self.tracks.len())
            .ok_or_else(|| anyhow!("no track {label}"))?;
        Ok((i, self.tracks[i].clone()))
    }

    fn track_by_media(&self, media_id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id.to_string() == media_id)
    }

    /// Queue `n`'s order as labels.
    fn order(&self, n: usize) -> Result<Vec<String>> {
        Ok(self
            .queue(n)?
            .items
            .iter()
            .map(|i| self.track_label(&i.media_id))
            .collect())
    }

    fn item_for(&self, n: usize, label: &str) -> Result<String> {
        self.queue(n)?
            .items
            .iter()
            .find(|i| self.track_label(&i.media_id) == label)
            .map(|i| i.id.clone())
            .ok_or_else(|| anyhow!("{label} is not in cloud queue {n}"))
    }

    fn item_name(&self, item_id: Option<&str>) -> String {
        match item_id {
            Some(id) => self
                .item_names
                .get(id)
                .cloned()
                .unwrap_or_else(|| "an item the probe did not create".into()),
            None => "no item reported".into(),
        }
    }

    fn seen(&self) -> Seen {
        Seen {
            joined: self.view.joined,
            state: self.view.state.clone(),
            item: self.view.current_item().map(|i| self.item_name(Some(i))),
            progress_ms: self.view.progress.map(|(_, p)| p),
        }
    }

    fn status_line(&self) -> String {
        let mut s = format!("  status: {}", self.seen().describe());
        if let Some(level) = self.view.level() {
            s.push_str(&format!(", volume {level}"));
        }
        s
    }

    fn select_msg(&self, item_id: &str) -> Result<Value> {
        let (_, queue) = self
            .queues
            .iter()
            .find(|(_, q)| q.items.iter().any(|i| i.id == item_id))
            .ok_or_else(|| anyhow!("the item is in no live queue"))?;
        let media = &queue
            .items
            .iter()
            .find(|i| i.id == item_id)
            .ok_or_else(|| anyhow!("no such item"))?
            .media_id;
        let track = self
            .track_by_media(media)
            .ok_or_else(|| anyhow!("unknown track {media}"))?;
        // TIDAL desktop's `selectItem` sends this policy.
        Ok(json!({
            "command": "selectQueueItem",
            "mediaInfo": cast::media_info(item_id, track),
            "policy": {"canNext": true, "canPrevious": true},
        }))
    }

    /// `loadCloudQueue` for queue `n` from its first item, then waits for
    /// PLAYING (with an explicit `play` after 10 s, as the bench needed).
    /// `Some(true)` when it started on its own, `None` if it never played.
    async fn load(&mut self, n: usize) -> Result<Option<bool>> {
        let queue = self.queue(n)?.clone();
        let first = queue
            .items
            .first()
            .ok_or_else(|| anyhow!("cloud queue {n} is empty"))?
            .clone();
        let track = self
            .track_by_media(&first.media_id)
            .ok_or_else(|| anyhow!("unknown first track"))?
            .clone();
        let msg = cast::load_cloud_queue(
            &queue,
            &first.id,
            &track,
            &self.login.access_token,
            &self.opts.quality,
        );
        let describe = format!(
            "loadCloudQueue (queue {n}: {} items, quality {}, repeat {})",
            queue.items.len(),
            self.opts.quality,
            queue.repeat_mode
        );
        self.dev()?.request(msg, &describe).await?;
        let item = first.id.clone();
        self.observe(secs(10), |v| v.playing_item(&item)).await?;
        if self.view.playing_item(&item) {
            return Ok(Some(true));
        }
        self.log
            .line("Not playing after 10 s; sending an explicit play.");
        self.request(json!({"command": "play"}), "play", secs(5))
            .await?;
        self.observe(secs(20), |v| v.playing_item(&item)).await?;
        Ok(self.view.playing_item(&item).then_some(false))
    }

    // ----- P1: queue edits ------------------------------------------------

    async fn p1(&mut self) -> Result<()> {
        let first: Vec<Track> = self.tracks[..plan::P1_FIRST].to_vec();
        let queue = tidal::create_queue(
            &self.http,
            &self.login.access_token,
            &self.session.country_code,
            &first,
            "off",
        )
        .await?;
        let etag = queue.etag.is_some();
        self.add_queue(1, queue);
        self.log.line(format!(
            "Cloud queue 1 created: {} (ETag returned: {}).",
            self.order(1)?.join(" "),
            if etag { "yes" } else { "no" }
        ));
        self.connect(secs(10))
            .await
            .map_err(ConnectError::into_anyhow)?;
        if !self.start_session(secs(10)).await? {
            self.log
                .line("No notifySessionStarted within 10 s; continuing anyway.");
        }
        self.check()?;
        match self.load(1).await? {
            None => {
                self.verdict(
                    "P1 load",
                    Outcome::Fail("the device did not report PLAYING".into()),
                );
                bail!("the device did not play queue 1, so nothing else can be tested");
            }
            Some(own) => self.verdict(
                "P1 load",
                Outcome::Ok(format!(
                    "{} items, PLAYING {}",
                    plan::P1_FIRST,
                    if own {
                        "on its own"
                    } else {
                        "after an explicit play"
                    }
                )),
            ),
        }
        self.observe(secs(5), |_| false).await?;
        self.log.line(self.status_line());

        for (step, edit) in plan::p1_script() {
            self.check()?;
            self.log.line(format!("{step}: {edit:?}"));
            let outcome = self.p1_edit(&edit).await?;
            self.verdict(step, outcome);
        }

        self.check()?;
        let target = self.item_for(1, plan::P1_NEXT_TARGET)?;
        let (_, code) = self
            .request(json!({"command": "next"}), "next", secs(5))
            .await?;
        self.observe(secs(15), |v| v.current_item() == Some(target.as_str()))
            .await?;
        self.log.line(self.status_line());
        let now = self.item_name(self.view.current_item());
        let effect = if self.view.current_item() == Some(target.as_str()) {
            Ok(format!("reached {now}, the moved item"))
        } else {
            Err(format!(
                "expected q1:{}, the moved item; now on {now}",
                plan::P1_NEXT_TARGET
            ))
        };
        self.verdict("P1 next -> moved item", judge(code, effect));
        Ok(())
    }

    /// One P1 edit: the HTTP write (with `If-Match`), the server's new
    /// order, `refreshQueue`, and whether the current track kept playing.
    async fn p1_edit(&mut self, edit: &Edit) -> Result<Outcome> {
        let before = self.order(1)?;
        let expected = plan::apply(&before, edit);
        let current = self.view.current_item().map(str::to_string);
        let http = self.http.clone();
        let token = self.login.access_token.clone();
        let cc = self.session.country_code.clone();
        let had_etag = self.queue(1)?.etag.is_some();
        let written = match edit {
            Edit::Append { after, new } | Edit::Prepend { before: after, new } => {
                let anchor = match after {
                    Some(label) => Some(self.item_for(1, label)?),
                    None => None,
                };
                let mut tracks = Vec::new();
                for label in new {
                    tracks.push(self.track_by_label(label)?);
                }
                let refs: Vec<(usize, &Track)> = tracks.iter().map(|(i, t)| (*i, t)).collect();
                let mode = if matches!(edit, Edit::Append { .. }) {
                    "append"
                } else {
                    "prepend"
                };
                let queue = self.queue_mut(1)?;
                tidal::add_items(&http, &token, &cc, queue, anchor.as_deref(), &refs, mode).await
            }
            Edit::Move { after, ids } => {
                let after = self.item_for(1, after)?;
                let mut moved = Vec::new();
                for label in ids {
                    moved.push(self.item_for(1, label)?);
                }
                let moved: Vec<&str> = moved.iter().map(String::as_str).collect();
                let queue = self.queue_mut(1)?;
                tidal::move_items(&http, &token, &cc, queue, &after, &moved).await
            }
            Edit::Remove(label) => {
                let uid = self.item_for(1, label)?;
                let queue = self.queue_mut(1)?;
                tidal::remove_item(&http, &token, &cc, queue, &uid).await
            }
        };
        let written = match written {
            Ok(w) => w,
            Err(e) => {
                self.log.line(format!("  queue write failed: {e:#}"));
                return Ok(Outcome::Fail(short(&e)));
            }
        };
        self.log.line(format!(
            "  -> HTTP {}{}; next ETag {}",
            written.status,
            if had_etag {
                " (sent with If-Match)"
            } else {
                " (no ETag to send)"
            },
            if written.etag_in_response {
                "in the response"
            } else {
                "read back with GET"
            }
        ));
        match tidal::queue_items(&http, &token, &cc, self.queue(1)?).await {
            Ok(items) => {
                self.queue_mut(1)?.items = items;
                self.name_items(1);
            }
            Err(e) => {
                return Ok(Outcome::Fail(format!(
                    "the write worked, but reading the queue back failed: {}",
                    short(&e)
                )))
            }
        }
        let got = self.order(1)?;
        self.log
            .line(format!("  queue 1 is now: {}", got.join(" ")));
        let order = if got == expected {
            "order as expected".to_string()
        } else {
            format!(
                "ORDER DIFFERS: got {}, expected {}",
                got.join(" "),
                expected.join(" ")
            )
        };
        let queue_id = self.queue(1)?.id.clone();
        let (_, code) = self
            .request(
                json!({"command": "refreshQueue", "queueId": queue_id}),
                "refreshQueue",
                secs(10),
            )
            .await?;
        self.observe(secs(4), |_| false).await?;
        self.log.line(self.status_line());
        // Compared by track, not item id: if the server re-issued item ids on
        // the write, that is a finding of its own, not a stopped track.
        let now_item = self.view.current_item().map(str::to_string);
        let kept = self.item_name(now_item.as_deref()) == self.item_name(current.as_deref())
            && self.view.is("PLAYING");
        let reissued = match &now_item {
            Some(id) if !self.queue(1)?.items.iter().any(|i| &i.id == id) => {
                "; NOTE: the playing item's id is no longer in the queue (ids re-issued?)"
            }
            _ => "",
        };
        let chain = if had_etag {
            "If-Match chain ok"
        } else {
            "no ETag to chain"
        };
        let effect = if kept {
            Ok(format!(
                "HTTP {}, {chain}; refreshQueue; current track kept playing; {order}{reissued}",
                written.status
            ))
        } else {
            Err(format!(
                "the current track did not keep playing ({}); {order}",
                self.seen().describe()
            ))
        };
        Ok(judge(code, effect))
    }

    // ----- P2: transport --------------------------------------------------

    async fn p2(&mut self) -> Result<()> {
        let ids: Vec<String> = self.queue(1)?.items.iter().map(|i| i.id.clone()).collect();
        let cur_idx = self
            .view
            .current_item()
            .and_then(|c| ids.iter().position(|i| i == c))
            .unwrap_or(0);
        let target_idx = (cur_idx + 2).min(ids.len().saturating_sub(1));
        if target_idx <= cur_idx {
            self.verdict(
                "P2 select later item",
                Outcome::Fail("the queue has no later item".into()),
            );
            return Ok(());
        }
        let target = ids[target_idx].clone();
        let name = self.item_name(Some(&target));

        // A later item.
        let msg = self.select_msg(&target)?;
        let (_, code) = self
            .request(msg, &format!("selectQueueItem ({name})"), secs(10))
            .await?;
        self.observe(secs(10), |v| v.playing_item(&target)).await?;
        self.log.line(self.status_line());
        let effect = if self.view.playing_item(&target) {
            Ok(format!("now playing {name}"))
        } else {
            Err(format!("expected {name}; {}", self.seen().describe()))
        };
        self.verdict("P2 select later item", judge(code, effect));

        // The current item again: does it restart?
        self.observe(secs(8), |_| false).await?;
        let current = self.view.current_item().map(str::to_string);
        let before = self.view.progress;
        let msg = self.select_msg(current.as_deref().unwrap_or(&target))?;
        let sent = Instant::now();
        let (_, code) = self
            .request(msg, "selectQueueItem (the current item)", secs(10))
            .await?;
        self.observe(secs(4), |_| false).await?;
        self.log.line(self.status_line());
        let effect = match (before, self.view.progress) {
            (Some((tb, pb)), Some((ta, pa))) if ta > sent => {
                let expected = pb + ms(ta - tb) as u64;
                if pa + 3000 < expected {
                    Ok(format!(
                        "restarted the track ({} -> {})",
                        seconds(pb),
                        seconds(pa)
                    ))
                } else {
                    Ok(format!(
                        "did not restart (kept playing, now at {})",
                        seconds(pa)
                    ))
                }
            }
            _ => Err("no position report after it, so a restart cannot be told".into()),
        };
        self.verdict("P2 select current item", judge(code, effect));

        // previous
        let item_before = self.view.current_item().map(str::to_string);
        let progress_at_send = self.view.progress.map(|(_, p)| p);
        let sent = Instant::now();
        let (_, code) = self
            .request(json!({"command": "previous"}), "previous", secs(5))
            .await?;
        let before_clone = item_before.clone();
        self.observe(secs(5), move |v| {
            v.current_item().map(str::to_string) != before_clone
        })
        .await?;
        self.observe(secs(2), |_| false).await?;
        self.log.line(self.status_line());
        let now_item = self.view.current_item().map(str::to_string);
        let at_send = progress_at_send.map_or("unknown".into(), seconds);
        let effect = if now_item != item_before {
            let prior = item_before
                .as_ref()
                .and_then(|b| ids.iter().position(|i| i == b))
                .and_then(|i| i.checked_sub(1))
                .map(|i| ids[i].clone());
            let which = if now_item == prior {
                " (the item before)"
            } else {
                ""
            };
            Ok(format!(
                "moved to {}{which}; the position was {at_send} when sent",
                self.item_name(now_item.as_deref())
            ))
        } else {
            match self.view.progress {
                Some((t, p)) if t > sent && p < 3000 && progress_at_send.is_some_and(|b| b > p) => {
                    Ok(format!("restarted the current track (it was at {at_send})"))
                }
                _ => Err(format!("no change seen (the position was {at_send})")),
            }
        };
        self.verdict("P2 previous", judge(code, effect));

        // seek
        let duration_ms = self
            .view
            .current_item()
            .and_then(|i| {
                self.queue(1)
                    .ok()?
                    .items
                    .iter()
                    .find(|x| x.id == i)
                    .cloned()
            })
            .and_then(|item| {
                self.track_by_media(&item.media_id)
                    .map(|t| t.duration_s * 1000)
            })
            .unwrap_or(0);
        let target_ms: u64 = if duration_ms >= 90_000 {
            60_000
        } else {
            (duration_ms / 2).max(5_000)
        };
        let sent = Instant::now();
        let (_, code) = self
            .request(
                json!({"command": "seek", "position": target_ms}),
                &format!("seek {}", seconds(target_ms)),
                secs(5),
            )
            .await?;
        let landed = move |v: &View| matches!(v.progress, Some((t, p)) if t > sent && p + 1500 >= target_ms && p <= target_ms + 8000);
        self.observe(secs(8), landed).await?;
        self.log.line(self.status_line());
        let effect = match self.view.progress {
            Some((t, p)) if landed(&self.view) => Ok(format!(
                "position {} reported {} ms after the seek",
                seconds(p),
                ms(t - sent)
            )),
            Some((_, p)) => Err(format!(
                "expected about {}; last position {}",
                seconds(target_ms),
                seconds(p)
            )),
            None => Err("no position report".into()),
        };
        self.verdict("P2 seek", judge(code, effect));

        // setRepeatMode, with the queue API's values.
        for (step, mode) in [
            ("P2 repeat off", "off"),
            ("P2 repeat all", "all"),
            ("P2 repeat one", "one"),
        ] {
            self.check()?;
            let sent = Instant::now();
            let (_, code) = self
                .request(
                    json!({"command": "setRepeatMode", "repeatMode": mode}),
                    &format!("setRepeatMode {mode}"),
                    secs(5),
                )
                .await?;
            self.observe(secs(2), |v| v.repeat.iter().any(|(t, _)| *t >= sent))
                .await?;
            let reported = self
                .view
                .repeat
                .iter()
                .rev()
                .find(|(t, _)| *t >= sent)
                .map(|(_, r)| r.to_string());
            let effect = Ok(match reported {
                Some(r) => format!("the device reports repeatMode {r}"),
                None => "no notifyQueueChanged followed".into(),
            });
            self.verdict(step, judge(code, effect));
        }
        self.log.line(self.status_line());
        Ok(())
    }

    // ----- P3: volume -----------------------------------------------------

    /// `setVolume` and the time until the device reports that level.
    async fn set_volume(&mut self, level: f64) -> Result<(Option<i64>, Result<u128, String>)> {
        let sent = Instant::now();
        let id = self
            .dev()?
            .request(
                json!({"command": "setVolume", "level": level}),
                &format!("setVolume {level:.2}"),
            )
            .await?;
        let reported = move |v: &View| {
            v.volumes
                .iter()
                .find(|(t, l, _)| *t >= sent && l.is_some_and(|l| plan::level_matches(l, level)))
                .map(|(t, _, _)| ms(*t - sent))
        };
        self.observe(secs(5), |v| reported(v).is_some()).await?;
        if self.view.result_for(id).is_none() {
            self.observe(secs(2), |v| v.result_for(id).is_some())
                .await?;
        }
        let latency = reported(&self.view).ok_or_else(|| {
            format!(
                "{level:.2}: no matching volume report in 5 s (last: {})",
                self.view
                    .level()
                    .map_or("none".to_string(), |l| l.to_string())
            )
        });
        Ok((self.view.result_for(id), latency))
    }

    async fn set_mute(&mut self, mute: bool) -> Result<(Option<i64>, Result<u128, String>)> {
        let sent = Instant::now();
        let id = self
            .dev()?
            .request(
                json!({"command": "setMute", "mute": mute}),
                &format!("setMute {mute}"),
            )
            .await?;
        let reported = move |v: &View| {
            v.volumes
                .iter()
                .find(|(t, _, m)| *t >= sent && *m == Some(mute))
                .map(|(t, _, _)| ms(*t - sent))
        };
        self.observe(secs(5), |v| reported(v).is_some()).await?;
        if self.view.result_for(id).is_none() {
            self.observe(secs(2), |v| v.result_for(id).is_some())
                .await?;
        }
        let latency =
            reported(&self.view).ok_or_else(|| format!("mute {mute}: no matching report in 5 s"));
        Ok((self.view.result_for(id), latency))
    }

    async fn p3(&mut self) -> Result<()> {
        let raw = self.view.level();
        self.start_volume = raw.map(plan::normalize_level);
        match raw {
            Some(r) => self
                .log
                .line(format!("Starting volume: {r} (as the device reported it).")),
            None => self.log.line(
                "The device has not reported its volume; P3 uses 0.10 and cannot restore it.",
            ),
        }
        let steps = plan::volume_steps(self.start_volume);
        let mut latencies = Vec::new();
        let mut problems = Vec::new();
        for level in &steps {
            self.check()?;
            let (code, latency) = self.set_volume(*level).await?;
            match (code, latency) {
                (Some(c), _) if c != 0 => problems.push(format!("{level:.2}: resultCode {c}")),
                (_, Err(e)) => problems.push(e),
                (_, Ok(t)) => latencies.push(t),
            }
            self.observe(secs(1), |_| false).await?;
        }
        latencies.sort_unstable();
        let spread = if latencies.is_empty() {
            String::new()
        } else {
            format!(
                "; latency min {} / median {} / max {} ms",
                latencies[0],
                latencies[latencies.len() / 2],
                latencies[latencies.len() - 1]
            )
        };
        let levels = steps
            .iter()
            .map(|l| format!("{l:.2}"))
            .collect::<Vec<_>>()
            .join(" ");
        let outcome = if problems.is_empty() {
            Outcome::Ok(format!(
                "{levels}: {}/{} reported{spread}",
                latencies.len(),
                steps.len()
            ))
        } else {
            Outcome::Fail(format!(
                "{levels}: {}/{} reported{spread}; {}",
                latencies.len(),
                steps.len(),
                problems.join("; ")
            ))
        };
        self.verdict("P3 volume steps", outcome);

        let mut parts = Vec::new();
        let mut failed = false;
        for mute in [true, false] {
            self.check()?;
            let (code, latency) = self.set_mute(mute).await?;
            let label = if mute { "on" } else { "off" };
            match (code, latency) {
                (Some(c), _) if c != 0 => {
                    failed = true;
                    parts.push(format!("{label}: resultCode {c}"));
                }
                (_, Err(e)) => {
                    failed = true;
                    parts.push(e);
                }
                (_, Ok(t)) => parts.push(format!("{label} reported after {t} ms")),
            }
            self.observe(secs(1), |_| false).await?;
        }
        let detail = parts.join(", ");
        self.verdict(
            "P3 mute",
            if failed {
                Outcome::Fail(detail)
            } else {
                Outcome::Ok(detail)
            },
        );

        let outcome = match self.start_volume {
            Some(v) => {
                let (code, latency) = self.set_volume(v).await?;
                judge(
                    code,
                    latency.map(|t| format!("back at {v:.2}, reported after {t} ms")),
                )
            }
            None => Outcome::Fail(format!(
                "the starting volume is unknown; left at {:.2}",
                plan::low_volume(None)
            )),
        };
        self.verdict("P3 restore volume", outcome);
        self.log.line(self.status_line());
        Ok(())
    }

    // ----- P5: the device on its own --------------------------------------

    async fn p5(&mut self) -> Result<()> {
        let queue = tidal::create_queue(
            &self.http,
            &self.login.access_token,
            &self.session.country_code,
            &self.tracks,
            "all",
        )
        .await?;
        let total_s: u64 = self.tracks.iter().map(|t| t.duration_s).sum();
        self.add_queue(2, queue);
        self.log.line(format!(
            "Cloud queue 2 created: {} tracks, {} of music, repeat all.",
            self.tracks.len(),
            plan::fmt_dur(total_s as i64)
        ));
        let started = self.load(2).await?;
        self.check()?;
        if started.is_none() {
            self.verdict(
                "P5 long queue",
                Outcome::Fail("the device did not play queue 2".into()),
            );
            bail!("the device did not play the long queue, so P5 cannot run");
        }
        let low = plan::low_volume(self.start_volume);
        let (code, latency) = self.set_volume(low).await?;
        if let Some(issue) = match (code, &latency) {
            (Some(c), _) if c != 0 => Some(format!("resultCode {c}")),
            (_, Err(e)) => Some(e.clone()),
            _ => None,
        } {
            self.log.line(format!(
                "WARNING: setting the low volume did not confirm: {issue}"
            ));
        }
        // Queue 1 is no longer played; delete it now while its login works.
        let q1 = self.queue(1)?.id.clone();
        match tidal::delete_queue(
            &self.http,
            &self.login.access_token,
            &self.session.country_code,
            &q1,
        )
        .await
        {
            Ok(()) => {
                self.queues.retain(|(n, _)| *n != 1);
                self.log.line("Cloud queue 1 deleted.");
            }
            Err(e) => self.log.line(format!(
                "WARNING: could not delete cloud queue 1 yet (cleanup retries): {e:#}"
            )),
        }
        self.observe(secs(5), |_| false).await?;
        self.log.line(self.status_line());
        let start = self.seen();
        self.verdict(
            "P5 long queue",
            Outcome::Ok(format!(
                "{} tracks, repeat all, volume {low:.2}; {}",
                self.tracks.len(),
                start.describe()
            )),
        );

        let mode = self.opts.mode;
        let start_wall = tidal::unix_now();
        let length = plan::p5_length(
            mode,
            start_wall,
            self.login.expires_at,
            self.opts.p5_length_s,
        );
        let offsets = plan::p5_checkpoints(length, plan::p5_every(mode, self.opts.p5_every_s));
        let about = match mode {
            Mode::Quick => format!("checks after {}", plan::list_times(&offsets)),
            Mode::Long => format!(
                "{}, {} checks",
                plan::expiry_note(self.login.expires_at.map(|e| start_wall - e)),
                offsets.len()
            ),
        };
        self.log.line(format!(
            "P5 runs {} ({about}). Leaving the device on its own now.",
            plan::fmt_dur(length),
        ));
        self.drop_connection(
            "Dropped the connection without endSession; the device is on its own.",
        );

        let mut checks: Vec<Check> = Vec::new();
        let mut last_seen_playing = start.clone();
        let mut next = 0;
        let mut last_tick = start_wall;
        while next < offsets.len() {
            loop {
                if interrupt::is_set() {
                    return Err(Interrupted.into());
                }
                let now = tidal::unix_now();
                if now - last_tick > 60 {
                    self.log.line(format!(
                        "The PC was asleep or suspended for about {}; continuing.",
                        plan::fmt_dur(now - last_tick)
                    ));
                }
                last_tick = now;
                let elapsed = now - start_wall;
                if let Some((due, skipped)) = plan::next_due(&offsets, next, elapsed) {
                    if skipped > 0 {
                        self.log.line(format!(
                            "Skipping {skipped} check(s) that fell in that gap."
                        ));
                    }
                    next = due;
                    break;
                }
                self.log.status(format!(
                    "P5: check {}/{} in {}, P5 ends in {} (Ctrl+C stops and cleans up)",
                    next + 1,
                    offsets.len(),
                    plan::fmt_clock(offsets[next] - elapsed),
                    plan::fmt_clock(length - elapsed)
                ));
                tokio::select! {
                    _ = tokio::time::sleep(secs(1)) => {}
                    _ = interrupt::wait() => {}
                }
            }
            let check = self
                .p5_check(next + 1, offsets.len(), offsets[next])
                .await?;
            let outcome = plan::check_outcome(mode, &check, &last_seen_playing);
            if let (Outcome::Ok(_), Ok(seen)) = (&outcome, &check.reached) {
                last_seen_playing = seen.clone();
            }
            self.verdict(&format!("{} {}", plan::P5_CHECK, check.n), outcome);
            checks.push(check);
            next += 1;
        }
        let verdict = plan::p5_verdict(mode, &start, &checks);
        let verdict = if self.p5_login_changed {
            match verdict {
                Outcome::Ok(d) => Outcome::Ok(format!(
                    "{d}; NOTE: OxiTide's saved login changed during P5"
                )),
                Outcome::Fail(d) => Outcome::Fail(format!(
                    "{d}; NOTE: OxiTide's saved login changed during P5"
                )),
                other => other,
            }
        } else {
            verdict
        };
        self.verdict("P5", verdict);
        Ok(())
    }

    /// One P5 look: reconnect, `startSession`, read what the device says,
    /// drop again. Sends nothing else.
    async fn p5_check(&mut self, n: usize, total: usize, at_s: i64) -> Result<Check> {
        let now = tidal::unix_now();
        let since_expiry_s = match self.opts.mode {
            Mode::Quick => None,
            Mode::Long => self.login.expires_at.map(|e| now - e),
        };
        let check = Check {
            n,
            at_s,
            since_expiry_s,
            reached: Err(String::new()),
        };
        self.log.line(format!(
            "P5 check {n}/{total} ({})",
            plan::when(self.opts.mode, &check)
        ));
        // Read-only, to notice whether OxiTide renewed the login meanwhile.
        match tidal::read_login(&self.opts.keyring_service) {
            Ok(l) if l.access_token != self.first_token => {
                self.note_token(&l.access_token);
                if !self.p5_login_changed {
                    self.p5_login_changed = true;
                    self.log.line(
                        "NOTE: OxiTide's saved login changed during P5. Was OxiTide opened? \
                         (P5 is meant to run with OxiTide closed.)",
                    );
                }
            }
            Ok(_) => {}
            Err(e) => self
                .log
                .line(format!("Could not read the saved login: {e:#}")),
        }
        let reached = match self.connect(secs(10)).await {
            Err(ConnectError::Tls) => {
                Err("the device certificate did not verify; nothing was sent".into())
            }
            Err(ConnectError::Other(e)) => Err(short(&e)),
            Ok(()) => match self.start_session(secs(10)).await {
                Err(e) => Err(short(&e)),
                Ok(_) => {
                    let Some(dev) = self.dev.as_mut() else {
                        bail!("not connected to the device");
                    };
                    let looked = dev
                        .observe(&mut self.view, secs(8), |v| {
                            v.last_status_at.is_some() && v.current_item().is_some()
                        })
                        .await;
                    match looked {
                        Err(e) => Err(short(&e)),
                        Ok(()) => {
                            // A second for a fresher position report.
                            if let Some(dev) = self.dev.as_mut() {
                                let _ = dev.observe(&mut self.view, secs(1), |_| false).await;
                            }
                            Ok(self.seen())
                        }
                    }
                }
            },
        };
        if interrupt::is_set() {
            return Err(Interrupted.into());
        }
        if reached.is_ok() {
            self.log.line(self.status_line());
        }
        self.drop_connection("Dropped the connection again (no endSession).");
        Ok(Check { reached, ..check })
    }

    /// Scrubs a token read from the keyring as `<token-N>`, before anything
    /// could log it.
    fn note_token(&mut self, token: &str) {
        if !self.known_tokens.iter().any(|t| t == token) {
            self.known_tokens.push(token.to_string());
            self.log
                .scrubber
                .add(token, &format!("token-{}", self.known_tokens.len()));
        }
    }

    // ----- the restart ----------------------------------------------------

    /// Asks the tester to start OxiTide (which renews the expired login on
    /// startup), then re-reads the keyring. False when the tester skips.
    async fn restart(&mut self) -> Result<bool> {
        self.log.plain(
            "\n===== Your turn =====\n\
             Start OxiTide now and wait until its Home page has loaded: that renews your TIDAL\n\
             login. Don't play anything in it; you can close it again once it has loaded.\n\
             Then come back to this window and press Enter.",
        );
        loop {
            let line = tokio::select! {
                l = console::read_line() => l,
                _ = interrupt::wait() => return Err(Interrupted.into()),
            };
            let Some(line) = line else {
                self.verdict(
                    "Restart (login renewed)",
                    Outcome::Fail("no console input".into()),
                );
                return Ok(false);
            };
            if line.trim().eq_ignore_ascii_case("skip") {
                self.verdict(
                    "Restart (login renewed)",
                    Outcome::Fail("skipped by the tester; P4 needs a renewed login".into()),
                );
                return Ok(false);
            }
            let renewed = match tidal::read_login(&self.opts.keyring_service) {
                Ok(l) => l,
                Err(e) => {
                    self.log
                        .line(format!("Could not read the saved login: {e:#}"));
                    self.log
                        .plain("Press Enter to check again, or type skip and press Enter to finish without P4.");
                    continue;
                }
            };
            self.note_token(&renewed.access_token);
            let changed = renewed.access_token != self.first_token;
            if !changed && !self.opts.same_login_ok {
                self.log.line("The saved login has not changed yet.");
                self.log.plain(
                    "If OxiTide is still loading, wait for its Home page. Press Enter to check again,\n\
                     or type skip and press Enter to finish without P4.",
                );
                continue;
            }
            // The renewed token must work and belong to the same account.
            let session = tidal::fetch_session(&self.http, &renewed.access_token).await?;
            self.log.scrubber.add(&session.session_id, "session-id-2");
            if session.user_id != self.session.user_id {
                self.verdict(
                    "Restart (login renewed)",
                    Outcome::Fail("OxiTide is now signed in to a different account".into()),
                );
                return Ok(false);
            }
            let left = renewed
                .minutes_left
                .map_or("no expiry saved".to_string(), |m| {
                    format!("valid for {} more", plan::fmt_dur(m * 60))
                });
            let what = if changed {
                format!("OxiTide renewed the login ({left})")
            } else {
                format!("unchanged login accepted by --p4-same-login ({left})")
            };
            self.p4_login_note = if changed {
                "renewed login".into()
            } else {
                "same login (no renewal; --p4-same-login)".into()
            };
            self.login = renewed;
            self.verdict("Restart (login renewed)", Outcome::Ok(what));
            return Ok(true);
        }
    }

    // ----- P4: updateServerInfo -------------------------------------------

    /// The quick run's P4 hands the device the run's own login again. The
    /// keyring is re-read first (read-only): if OxiTide happened to renew the
    /// login meanwhile, P4 uses the newer token, and its verdict says so.
    async fn p4_current_login(&mut self) {
        let note = match tidal::read_login(&self.opts.keyring_service) {
            Err(e) => {
                self.log
                    .line(format!("Could not re-read the saved login: {e:#}"));
                "same login (no renewal; the saved login could not be re-read)".to_string()
            }
            Ok(saved) if saved.access_token == self.login.access_token => {
                "same login (no renewal)".to_string()
            }
            Ok(saved) => {
                self.note_token(&saved.access_token);
                self.log
                    .line("OxiTide's saved login changed during the run (was OxiTide opened?).");
                match tidal::fetch_session(&self.http, &saved.access_token).await {
                    Ok(s) if s.user_id == self.session.user_id => {
                        self.log.scrubber.add(&s.session_id, "session-id-2");
                        self.login = saved;
                        "OxiTide renewed the login during the run; P4 used the newer token"
                            .to_string()
                    }
                    Ok(s) => {
                        self.log.scrubber.add(&s.session_id, "session-id-2");
                        "same login (no renewal); OxiTide's saved login is now another \
                         account's, so it was not used"
                            .to_string()
                    }
                    Err(e) => format!(
                        "same login (no renewal); OxiTide's newer saved login did not work, \
                         so it was not used: {}",
                        short(&e)
                    ),
                }
            }
        };
        self.log.line(format!("P4 uses: {note}."));
        self.p4_login_note = note;
    }

    async fn p4(&mut self) -> Result<()> {
        match self.connect(secs(10)).await {
            Ok(()) => {}
            Err(e) => {
                let e = e.into_anyhow();
                self.verdict("P4 reconnect", Outcome::Fail(short(&e)));
                return Err(e);
            }
        }
        let started = self.start_session(secs(10)).await?;
        self.check()?;
        self.observe(secs(5), |v| v.last_status_at.is_some())
            .await?;
        self.log.line(self.status_line());
        if !started {
            self.verdict(
                "P4 reconnect",
                Outcome::Fail("no notifySessionStarted within 10 s".into()),
            );
            bail!("the device did not start a session for P4");
        }
        self.verdict("P4 reconnect", Outcome::Ok(self.seen().describe()));

        let errors_before = self.view.server_errors.len();
        let note = self.p4_login_note.clone();
        let (content, queue) = cast::server_infos(&self.login.access_token, &self.opts.quality);
        let (_, code) = self
            .request(
                json!({
                    "command": "updateServerInfo",
                    "contentServerInfo": content,
                    "queueServerInfo": queue,
                }),
                &format!(
                    "updateServerInfo (both server infos, access token only, no refresh token; {note})"
                ),
                secs(10),
            )
            .await?;
        self.observe(secs(10), |_| false).await?;
        self.log.line(self.status_line());
        let new_errors = self.view.server_errors[errors_before..].to_vec();
        let effect = if new_errors.is_empty() {
            Ok(format!(
                "{note}; no server error in 10 s; {}",
                self.seen().describe()
            ))
        } else {
            Err(format!("{note}; {}", new_errors.join(" | ")))
        };
        self.verdict("P4 updateServerInfo", judge(code, effect));

        let errors_before = self.view.server_errors.len();
        let item_before = self.view.current_item().map(str::to_string);
        let (_, code) = self
            .request(json!({"command": "next"}), "next", secs(5))
            .await?;
        let before = item_before.clone();
        let moved_and_playing = move |v: &View| {
            v.current_item().map(str::to_string) != before
                && v.current_item().is_some_and(|i| v.playing_item(i))
        };
        self.observe(secs(15), &moved_and_playing).await?;
        let mut needed_play = false;
        if !moved_and_playing(&self.view)
            && self.view.current_item().map(str::to_string) != item_before
        {
            needed_play = true;
            self.log
                .line("Moved but not playing after 15 s; sending play.");
            self.request(json!({"command": "play"}), "play", secs(5))
                .await?;
            self.observe(secs(10), &moved_and_playing).await?;
        }
        self.log
            .line("Listening 20 s for server errors while the new track streams...");
        self.observe(secs(20), |_| false).await?;
        self.log.line(self.status_line());
        let new_errors = self.view.server_errors[errors_before..].to_vec();
        let effect = if !new_errors.is_empty() {
            Err(new_errors.join(" | "))
        } else if self.view.current_item().map(str::to_string) == item_before {
            Err(format!("did not move on ({})", self.seen().describe()))
        } else if !self.view.is("PLAYING") {
            Err(format!(
                "moved but is not playing ({})",
                self.seen().describe()
            ))
        } else {
            Ok(format!(
                "{}{}; no server error in 20 s",
                self.seen().describe(),
                if needed_play {
                    " after an explicit play"
                } else {
                    ""
                }
            ))
        };
        self.verdict("P4 next after update", judge(code, effect));
        Ok(())
    }

    // ----- cleanup, on every exit path ------------------------------------

    /// Ends the device session (reconnecting if P5 left it on its own) and
    /// deletes every cloud queue still alive. Ignores further interrupts.
    async fn cleanup(&mut self, normal: bool) {
        let hurry = interrupt::is_set();
        let budget = |normal_s: u64, hurry_ms: u64| {
            if hurry {
                Duration::from_millis(hurry_ms)
            } else {
                secs(normal_s)
            }
        };
        if self.dev.as_ref().is_some_and(|d| d.closed) {
            self.drop_connection("The connection to the device is closed.");
        }
        if let Some(dev) = self.dev.as_mut() {
            dev.ignore_interrupt = true;
        }
        if self.dev.is_none() && self.session_on_device {
            self.log
                .line("Reconnecting to end the session on the device...");
            match device::connect(self.log, &self.endpoint, budget(10, 2500)).await {
                Ok(ws) => {
                    let mut dev = Device::new(self.log, ws);
                    dev.ignore_interrupt = true;
                    self.dev = Some(dev);
                    self.view = View::default();
                    if let Err(e) = self.start_session(budget(10, 1500)).await {
                        self.log.line(format!("startSession failed: {e:#}"));
                    }
                }
                Err(e) => self.log.line(format!(
                    "Could not reconnect: {:#}. The device may keep playing until you stop it in its own app.",
                    e.into_anyhow()
                )),
            }
        }
        let end = match self.dev.as_mut() {
            None if self.session_on_device => Outcome::Fail(
                "could not reach the device to end the session; stop it in the device's app".into(),
            ),
            None => Outcome::Ok("no session was started on the device".into()),
            Some(dev) => {
                dev.ignore_interrupt = true;
                if normal && !dev.closed {
                    if let Some(v) = self.start_volume {
                        if let Ok(id) = dev
                            .request(
                                json!({"command": "setVolume", "level": v}),
                                &format!("setVolume {v:.2} (restore the starting volume)"),
                            )
                            .await
                        {
                            let _ = dev
                                .observe(&mut self.view, secs(3), |v| v.result_for(id).is_some())
                                .await;
                        }
                    }
                }
                let session_id = self
                    .view
                    .session_id
                    .clone()
                    .or_else(|| self.last_session_id.clone());
                let sent = match session_id {
                    Some(id) => {
                        dev.send(
                            json!({"command": "endSession", "sessionId": id, "stopCasting": true}),
                            "endSession (stopCasting)",
                        )
                        .await
                    }
                    None => dev
                        .request(json!({"command": "stop"}), "stop")
                        .await
                        .map(|_| ()),
                };
                match sent {
                    Ok(()) => {
                        let _ = dev
                            .observe(&mut self.view, budget(3, 1000), |v| v.session_ended)
                            .await;
                        let ended = self.view.session_ended || dev.closed;
                        dev.close().await;
                        Outcome::Ok(if ended {
                            "endSession sent; the device ended the session".into()
                        } else {
                            "endSession sent; no reply before closing".into()
                        })
                    }
                    Err(e) => Outcome::Fail(format!("could not send endSession: {}", short(&e))),
                }
            }
        };
        self.dev = None;
        self.verdict("End session", end);

        // The freshest login OxiTide has saved (read-only): after the long
        // P5 the first token has expired, and OxiTide may have renewed it.
        let mut token = self.login.access_token.clone();
        if let Ok(saved) = tidal::read_login(&self.opts.keyring_service) {
            let newer = match (saved.expires_at, self.login.expires_at) {
                (Some(a), Some(b)) => a > b,
                _ => saved.access_token != token,
            };
            if newer {
                self.note_token(&saved.access_token);
                token = saved.access_token;
            }
        }
        let total = self.queues.len();
        let mut problems = Vec::new();
        for (n, queue) in std::mem::take(&mut self.queues) {
            match tidal::delete_queue(&self.http, &token, &self.session.country_code, &queue.id)
                .await
            {
                Ok(()) => self.log.line(format!("Cloud queue {n} deleted.")),
                Err(e) => {
                    self.log
                        .line(format!("WARNING: could not delete cloud queue {n}: {e:#}"));
                    problems.push(format!("queue {n}: {}", short(&e)));
                }
            }
        }
        let outcome = if total == 0 {
            Outcome::Ok("none left to delete".into())
        } else if problems.is_empty() {
            Outcome::Ok(format!("{total} of {total}"))
        } else {
            Outcome::Fail(format!(
                "{} of {total}; {}",
                total - problems.len(),
                problems.join("; ")
            ))
        };
        self.verdict("Cloud queues deleted", outcome);
    }
}
