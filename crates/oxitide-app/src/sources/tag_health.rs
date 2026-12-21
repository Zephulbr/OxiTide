//! Tag health in the app (V2-D40): the cached result of the library-wide checks, the
//! ignores applied to it, and the recompute that follows a scan or a tag job.
//!
//! # Threads
//!
//! One plain thread (`oxitide-tag-health`) runs the pass. The pass reads the index on
//! its own read connection (`oxitide_local::health::check`), so the library views are
//! never held up, and it runs at normal priority: not on the scan thread (idle I/O class)
//! and never on a runtime worker. The thread holds the index only while a pass runs; the
//! cache holds a report, never an `Arc<Index>`, so removing Local can delete `local.db`
//! ([`TagHealth::pause`] waits for a pass in flight).
//!
//! # Recompute
//!
//! Every scan that changed something, every tag job and restore, and every folder
//! removal or "forget missing" calls [`TagHealth::note`]. The notes are debounced
//! ([`Debounce`], a pure state machine over injected instants): one pass runs once the
//! notes have been quiet for [`QUIET`], and at the latest [`LONGEST_WAIT`] after the first
//! of them, so a burst of scans and jobs is one recompute. A note that arrives while a
//! pass runs schedules the next one. The first call of [`TagHealth::current`] computes
//! on demand, and the first scan of a run always notes (a restart with an unchanged
//! library fires no other hook).
//!
//! Nothing here logs a tag value: an issue's subject, label and values hold them.

use std::collections::HashSet;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use oxitide_core::SourceState;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::health::{Issue, Report};
use serde::Serialize;

use crate::library::admin::on_plain_thread;
use crate::library::playlists::clock;
use crate::library::tag_health::{self, Ignore};
use crate::state::AppState;

/// The event sent after each recompute and each ignore change: `{count}`.
pub const TAG_HEALTH_CHANGED_EVENT: &str = "local_tag_health_changed";

/// How long the notes must be quiet before a pass runs.
pub const QUIET: Duration = Duration::from_millis(1_500);
/// The longest a pass waits after the first note of a burst.
pub const LONGEST_WAIT: Duration = Duration::from_secs(15);
/// How long removing Local waits for a pass in flight.
pub const STOP_WAIT: Duration = Duration::from_secs(10);
/// How long a first read waits for the first pass.
pub const FIRST_PASS_WAIT: Duration = Duration::from_secs(60);

/// What the service needs from the app. Tests substitute a fake.
pub trait HealthHost: Send + Sync + 'static {
    /// Runs the checks over the open index; `None` when Local has none (off, not set up,
    /// still opening, released). Blocking, on the service's thread.
    fn check(&self) -> Result<Option<Report>, String>;
    /// The ignores. Empty when `library.db` is not open. Blocking.
    fn ignores(&self) -> Vec<Ignore>;
    /// A pass finished (or the answer changed): `count` issues are shown.
    fn changed(&self, count: u32);
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub quiet: Duration,
    pub longest: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            quiet: QUIET,
            longest: LONGEST_WAIT,
        }
    }
}

/// When the next pass is due, from the notes so far. Pure: the caller supplies the
/// instants.
#[derive(Debug, Default)]
pub struct Debounce {
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debounce {
    pub fn note(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// A pass is wanted at once (a first read).
    pub fn demand(&mut self, now: Instant, timing: Timing) {
        self.first = Some(now.checked_sub(timing.longest).unwrap_or(now));
        self.last = Some(now.checked_sub(timing.quiet).unwrap_or(now));
    }

    /// When the pass is due: `quiet` after the last note, but no later than `longest`
    /// after the first. `None` with no note.
    pub fn due(&self, timing: Timing) -> Option<Instant> {
        let (first, last) = (self.first?, self.last?);
        Some((last + timing.quiet).min(first + timing.longest))
    }

    /// Takes the notes when the pass is due; they are then gone, so a note that arrives
    /// during the pass schedules the next.
    pub fn take_if_due(&mut self, now: Instant, timing: Timing) -> bool {
        match self.due(timing) {
            Some(due) if due <= now => {
                *self = Debounce::default();
                true
            }
            _ => false,
        }
    }
}

/// One finished pass.
#[derive(Debug, Clone, PartialEq)]
pub struct Computed {
    pub report: Report,
    /// Unix milliseconds; 0 for the empty answer of a library that is not open.
    pub at: i64,
}

impl Computed {
    fn empty(at: i64) -> Self {
        Self {
            report: Report::default(),
            at,
        }
    }
}

/// What `local_tag_health` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TagHealthDto {
    /// The issues that are not ignored.
    pub issues: Vec<Issue>,
    /// What may be right as it is (`IssueKind::is_hint`) and is not ignored: listed apart,
    /// never counted.
    pub hints: Vec<Issue>,
    /// The ignored issues and hints that still exist, to be listed apart and un-ignored.
    pub ignored: Vec<Issue>,
    /// `issues.len()`.
    pub count: u32,
    /// The tracks the pass looked at.
    pub tracks: u32,
    /// Unix milliseconds of the pass; 0 when there is none.
    pub computed_at: i64,
}

/// The payload of [`TAG_HEALTH_CHANGED_EVENT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TagHealthChangedDto {
    pub count: u32,
}

fn ignored_set(ignores: &[Ignore]) -> HashSet<(&str, &str)> {
    ignores
        .iter()
        .map(|ignore| (ignore.subject.as_str(), ignore.kind.as_str()))
        .collect()
}

/// The answer for a pass and the current ignores: the issues split, shown first.
pub fn answer(computed: &Computed, ignores: &[Ignore]) -> TagHealthDto {
    let ignored = ignored_set(ignores);
    let (mut hidden, mut hints, mut shown) = (Vec::new(), Vec::new(), Vec::new());
    for issue in &computed.report.issues {
        if ignored.contains(&(issue.subject.as_str(), issue.kind.as_str())) {
            hidden.push(issue.clone());
        } else if issue.kind.is_hint() {
            hints.push(issue.clone());
        } else {
            shown.push(issue.clone());
        }
    }
    TagHealthDto {
        count: u32::try_from(shown.len()).unwrap_or(u32::MAX),
        issues: shown,
        hints,
        ignored: hidden,
        tracks: computed.report.tracks,
        computed_at: computed.at,
    }
}

/// How many issues are shown with these ignores (a hint is no issue).
pub fn shown_count(computed: &Computed, ignores: &[Ignore]) -> u32 {
    let ignored = ignored_set(ignores);
    let count = computed
        .report
        .issues
        .iter()
        .filter(|issue| {
            !issue.kind.is_hint()
                && !ignored.contains(&(issue.subject.as_str(), issue.kind.as_str()))
        })
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The answer when Local is off, not set up or not open: nothing to fix.
pub fn empty_answer() -> TagHealthDto {
    answer(&Computed::empty(0), &[])
}

/// What local_tag_health answers: the cached pass (computed on the first call) with
/// the ignores applied. Empty with Local off or not set up. Never blocks a runtime worker.
pub async fn read(state: &AppState) -> Result<TagHealthDto, String> {
    let Some(source) = state.sources.local() else {
        return Ok(empty_answer());
    };
    let usable = state
        .sources
        .info(LOCAL_SOURCE_KEY)
        .is_some_and(|info| matches!(info.state, SourceState::Ready | SourceState::Unavailable));
    if !usable || source.health().is_none() {
        return Ok(empty_answer());
    }
    let ignores = match state.library() {
        Ok(library) => tag_health::list(&library).await?,
        Err(_) => Vec::new(),
    };
    let reader = Arc::clone(&source);
    let computed = on_plain_thread(move || {
        reader
            .health()
            .and_then(|health| health.current(FIRST_PASS_WAIT))
    })
    .await?;
    Ok(match computed {
        Some(computed) => answer(&computed, &ignores),
        None => empty_answer(),
    })
}

/// Ignores (ignore) or stops ignoring the issue (subject, kind) in library.db, then
/// tells the UI the new count.
pub async fn set_ignored(
    state: &AppState,
    subject: String,
    kind: String,
    ignore: bool,
) -> Result<(), String> {
    let library = state.library()?;
    let changed = if ignore {
        tag_health::add(&library, subject, kind).await?
    } else {
        tag_health::remove(&library, subject, kind).await?
    };
    if changed {
        if let Some(source) = state.sources.local() {
            on_plain_thread(move || {
                if let Some(health) = source.health() {
                    health.announce();
                }
            })
            .await?;
        }
    }
    Ok(())
}

struct State {
    debounce: Debounce,
    cache: Option<Arc<Computed>>,
    computing: bool,
    /// No pass runs (Local is being removed); [`TagHealth::resume`] ends it.
    paused: bool,
    stopping: bool,
}

struct Shared {
    host: Arc<dyn HealthHost>,
    timing: Timing,
    state: Mutex<State>,
    changed: Condvar,
    scanned: AtomicBool,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The service. Cheap to hold; the thread ends when it is dropped or shut down.
pub struct TagHealth {
    shared: Arc<Shared>,
}

impl TagHealth {
    pub fn start(host: Arc<dyn HealthHost>, timing: Timing) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            host,
            timing,
            state: Mutex::new(State {
                debounce: Debounce::default(),
                cache: None,
                computing: false,
                paused: false,
                stopping: false,
            }),
            changed: Condvar::new(),
            scanned: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("oxitide-tag-health".to_owned())
            .spawn(move || run(&worker))?;
        Ok(Self { shared })
    }

    /// The index changed (a tag job, a restore, a folder removed, missing tracks
    /// forgotten): recompute once the notes go quiet.
    pub fn note(&self) {
        let mut state = lock(&self.shared.state);
        state.debounce.note(Instant::now());
        drop(state);
        self.shared.changed.notify_all();
    }

    /// A scan ended. It notes when it changed something, and always the first of the run:
    /// a library that did not change since the last run fires no other hook, and the count
    /// must still be known.
    pub fn note_scan(&self, changed: bool) {
        let first = !self.shared.scanned.swap(true, Ordering::SeqCst);
        if changed || first {
            self.note();
        }
    }

    /// The last pass, computing the first one on demand. `None` when the service was shut
    /// down or the first pass did not finish in `wait`. Blocking: a plain thread.
    pub fn current(&self, wait: Duration) -> Option<Arc<Computed>> {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        let mut asked = false;
        loop {
            if let Some(cache) = &state.cache {
                return Some(Arc::clone(cache));
            }
            if state.stopping || state.paused {
                return None;
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            if !asked {
                state.debounce.demand(now, self.shared.timing);
                asked = true;
                self.shared.changed.notify_all();
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }

    /// Tells the UI how many issues are shown now, from the cached pass and the current
    /// ignores (after an ignore or a restore of one). Nothing when there is no pass yet.
    /// Blocking: it reads the ignores.
    pub fn announce(&self) {
        if let Some(cache) = self.cached() {
            let count = shown_count(&cache, &self.shared.host.ignores());
            self.shared.host.changed(count);
        }
    }

    /// The cached pass, if there is one, without waiting.
    pub fn cached(&self) -> Option<Arc<Computed>> {
        lock(&self.shared.state).cache.clone()
    }

    /// Local's data was removed: the answer is empty from now on.
    pub fn clear(&self) {
        let empty = Arc::new(Computed::empty(clock()));
        {
            let mut state = lock(&self.shared.state);
            state.cache = Some(empty);
            state.debounce = Debounce::default();
        }
        self.shared.changed.notify_all();
        self.shared.host.changed(0);
    }

    /// Stops passes and waits up to `wait` for one in flight to end, so the index it holds
    /// is released (removing Local deletes `local.db`). Returns whether no pass is running
    /// now; if one is, passes stay stopped until [`TagHealth::resume`].
    pub fn pause(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        state.paused = true;
        self.shared.changed.notify_all();
        while state.computing {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }

    /// Lets passes run again after a [`TagHealth::pause`] whose removal did not happen.
    pub fn resume(&self) {
        lock(&self.shared.state).paused = false;
        self.shared.changed.notify_all();
    }
}

impl Drop for TagHealth {
    fn drop(&mut self) {
        let mut state = lock(&self.shared.state);
        state.stopping = true;
        drop(state);
        self.shared.changed.notify_all();
    }
}

/// The thread: wait until a pass is due, run it, publish it.
fn run(shared: &Shared) {
    loop {
        {
            let mut state = lock(&shared.state);
            loop {
                if state.stopping {
                    return;
                }
                let now = Instant::now();
                if !state.paused && state.debounce.take_if_due(now, shared.timing) {
                    break;
                }
                if state.paused {
                    state = shared
                        .changed
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    continue;
                }
                state = match state.debounce.due(shared.timing) {
                    Some(due) => {
                        shared
                            .changed
                            .wait_timeout(state, due.saturating_duration_since(now))
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .0
                    }
                    None => shared
                        .changed
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner()),
                };
            }
            state.computing = true;
        }

        let outcome = catch_unwind(AssertUnwindSafe(|| shared.host.check()))
            .unwrap_or_else(|_| Err("the pass panicked".to_owned()));
        let now = clock();
        let (computed, announce) = match outcome {
            Ok(Some(report)) => (Some(Computed { report, at: now }), true),
            Ok(None) => (Some(Computed::empty(0)), false),
            Err(error) => {
                // The error is an index or database error: it names no tag value.
                tracing::warn!("the tag-health pass failed: {error}");
                (None, false)
            }
        };
        let count = computed.as_ref().filter(|_| announce).map(|computed| {
            let ignores = shared.host.ignores();
            shown_count(computed, &ignores)
        });
        {
            let mut state = lock(&shared.state);
            state.computing = false;
            match computed {
                Some(computed) => state.cache = Some(Arc::new(computed)),
                // A failed first pass still answers, so a reader does not wait for ever.
                None if state.cache.is_none() => state.cache = Some(Arc::new(Computed::empty(0))),
                None => {}
            }
        }
        shared.changed.notify_all();
        if let Some(count) = count {
            shared.host.changed(count);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use oxitide_local::health::IssueKind;

    use super::*;

    fn timing() -> Timing {
        Timing {
            quiet: Duration::from_millis(40),
            longest: Duration::from_millis(400),
        }
    }

    // --- the debounce, with instants of the test's own ---

    #[test]
    fn a_burst_is_due_once_it_has_been_quiet() {
        let t = Timing {
            quiet: Duration::from_secs(2),
            longest: Duration::from_secs(10),
        };
        let start = Instant::now();
        let mut gate = Debounce::default();
        assert_eq!(gate.due(t), None);
        gate.note(start);
        gate.note(start + Duration::from_secs(1));
        gate.note(start + Duration::from_secs(2));
        assert_eq!(gate.due(t), Some(start + Duration::from_secs(4)));
        assert!(!gate.take_if_due(start + Duration::from_secs(3), t));
        assert!(gate.take_if_due(start + Duration::from_secs(4), t));
        assert_eq!(gate.due(t), None, "taken: the notes are gone");
        assert!(!gate.take_if_due(start + Duration::from_secs(60), t));
    }

    #[test]
    fn a_stream_of_notes_cannot_hold_the_pass_back_for_ever() {
        let t = Timing {
            quiet: Duration::from_secs(2),
            longest: Duration::from_secs(10),
        };
        let start = Instant::now();
        let mut gate = Debounce::default();
        for second in 0..30 {
            gate.note(start + Duration::from_secs(second));
        }
        assert_eq!(gate.due(t), Some(start + Duration::from_secs(10)));
    }

    #[test]
    fn a_demand_is_due_at_once() {
        let t = Timing::default();
        let now = Instant::now();
        let mut gate = Debounce::default();
        gate.demand(now, t);
        assert!(gate.due(t).is_some_and(|due| due <= now));
    }

    // --- the service, over a fake host ---

    struct Fake {
        checks: AtomicUsize,
        events: Mutex<Vec<u32>>,
        report: Mutex<Option<Report>>,
        ignores: Mutex<Vec<Ignore>>,
        slow: Duration,
        fail: AtomicBool,
    }

    impl Fake {
        fn new(report: Option<Report>) -> Arc<Self> {
            Arc::new(Self {
                checks: AtomicUsize::new(0),
                events: Mutex::new(Vec::new()),
                report: Mutex::new(report),
                ignores: Mutex::new(Vec::new()),
                slow: Duration::ZERO,
                fail: AtomicBool::new(false),
            })
        }

        fn slow(report: Option<Report>, slow: Duration) -> Arc<Self> {
            Arc::new(Self {
                checks: AtomicUsize::new(0),
                events: Mutex::new(Vec::new()),
                report: Mutex::new(report),
                ignores: Mutex::new(Vec::new()),
                slow,
                fail: AtomicBool::new(false),
            })
        }

        fn checks(&self) -> usize {
            self.checks.load(Ordering::SeqCst)
        }

        fn events(&self) -> Vec<u32> {
            self.events.lock().unwrap().clone()
        }
    }

    impl HealthHost for Fake {
        fn check(&self) -> Result<Option<Report>, String> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            thread::sleep(self.slow);
            if self.fail.load(Ordering::SeqCst) {
                return Err("database is locked".to_owned());
            }
            Ok(self.report.lock().unwrap().clone())
        }

        fn ignores(&self) -> Vec<Ignore> {
            self.ignores.lock().unwrap().clone()
        }

        fn changed(&self, count: u32) {
            self.events.lock().unwrap().push(count);
        }
    }

    fn issue(subject: &str, kind: IssueKind) -> Issue {
        Issue {
            kind,
            subject: subject.to_owned(),
            album: None,
            label: "label".to_owned(),
            artist: None,
            art: Vec::new(),
            files: Vec::new(),
            values: Vec::new(),
            fix: None,
        }
    }

    fn report(issues: Vec<Issue>) -> Report {
        Report { issues, tracks: 7 }
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "the condition never held");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_burst_of_notes_is_one_pass_and_one_event() {
        let fake = Fake::new(Some(report(vec![issue("a", IssueKind::MissingTitle)])));
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        for _ in 0..25 {
            health.note();
            health.note_scan(true);
            thread::sleep(Duration::from_millis(2));
        }
        wait_until(|| !fake.events().is_empty());
        thread::sleep(Duration::from_millis(200));
        assert_eq!(fake.checks(), 1, "one recompute for the whole burst");
        assert_eq!(fake.events(), [1]);
    }

    #[test]
    fn a_note_during_a_pass_schedules_the_next_one() {
        let fake = Fake::slow(
            Some(report(vec![issue("a", IssueKind::MissingTitle)])),
            Duration::from_millis(150),
        );
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        health.note();
        wait_until(|| fake.checks() == 1);
        health.note();
        wait_until(|| fake.events().len() == 2);
        assert_eq!(fake.checks(), 2);
    }

    #[test]
    fn the_first_read_computes_and_later_reads_use_the_cache() {
        let fake = Fake::new(Some(report(vec![issue("a", IssueKind::MissingTitle)])));
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        assert!(health.cached().is_none());
        let first = health.current(Duration::from_secs(10)).expect("a pass");
        assert_eq!(first.report.issues.len(), 1);
        assert!(first.at > 0);
        let again = health.current(Duration::from_secs(10)).expect("cached");
        assert_eq!(first, again);
        assert_eq!(fake.checks(), 1);
    }

    #[test]
    fn the_first_scan_of_a_run_notes_even_when_nothing_changed() {
        let fake = Fake::new(Some(report(Vec::new())));
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        health.note_scan(false);
        wait_until(|| fake.checks() == 1);
        health.note_scan(false);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(
            fake.checks(),
            1,
            "a later scan that changed nothing is quiet"
        );
        health.note_scan(true);
        wait_until(|| fake.checks() == 2);
    }

    #[test]
    fn no_index_answers_empty_and_sends_no_event() {
        let fake = Fake::new(None);
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        let computed = health.current(Duration::from_secs(10)).expect("empty");
        assert!(computed.report.issues.is_empty());
        assert_eq!(computed.at, 0);
        assert!(fake.events().is_empty());
    }

    #[test]
    fn a_failed_first_pass_still_answers_and_a_later_failure_keeps_the_old_one() {
        let fake = Fake::new(Some(report(vec![issue("a", IssueKind::MissingTitle)])));
        fake.fail.store(true, Ordering::SeqCst);
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        let first = health.current(Duration::from_secs(10)).expect("an answer");
        assert!(first.report.issues.is_empty());

        fake.fail.store(false, Ordering::SeqCst);
        health.note();
        wait_until(|| !fake.events().is_empty());
        assert_eq!(health.cached().unwrap().report.issues.len(), 1);
        fake.fail.store(true, Ordering::SeqCst);
        health.note();
        wait_until(|| fake.checks() == 3);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(health.cached().unwrap().report.issues.len(), 1);
    }

    #[test]
    fn the_event_counts_only_the_issues_that_are_not_ignored() {
        let fake = Fake::new(Some(report(vec![
            issue("a", IssueKind::MissingTitle),
            issue("b", IssueKind::MissingTitle),
        ])));
        fake.ignores.lock().unwrap().push(Ignore {
            subject: "a".to_owned(),
            kind: "missing_title".to_owned(),
        });
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        health.note();
        wait_until(|| !fake.events().is_empty());
        assert_eq!(fake.events(), [1]);
    }

    #[test]
    fn pause_waits_for_a_pass_in_flight_and_runs_no_more_until_resumed() {
        let fake = Fake::slow(Some(report(Vec::new())), Duration::from_millis(200));
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        health.note();
        wait_until(|| fake.checks() == 1);
        assert!(health.pause(Duration::from_secs(10)));
        let after = fake.checks();
        health.note();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(fake.checks(), after, "a paused service runs no more passes");
        health.resume();
        wait_until(|| fake.checks() == after + 1);
    }

    #[test]
    fn clear_answers_empty_and_tells_the_ui() {
        let fake = Fake::new(Some(report(vec![issue("a", IssueKind::MissingTitle)])));
        let health = TagHealth::start(fake.clone(), timing()).unwrap();
        health.current(Duration::from_secs(10)).expect("a pass");
        health.clear();
        assert!(health.cached().unwrap().report.issues.is_empty());
        assert_eq!(fake.events().last(), Some(&0));
    }

    // --- the wire shape, against T38's job ---

    #[test]
    fn every_change_a_fix_can_make_is_one_the_tag_job_accepts() {
        use crate::sources::tag_edit::{EditDto, TagEditing};
        use oxitide_local::health::{CoverFrom, FixChange, Set};

        let changes = [
            FixChange {
                album: Some(Set::Set("Abbey Road".to_owned())),
                ..FixChange::default()
            },
            FixChange {
                album_artist: Some(Set::Set("The Beatles".to_owned())),
                ..FixChange::default()
            },
            FixChange {
                track_number: Some(Set::Set(3)),
                track_total: Some(Set::Set(12)),
                ..FixChange::default()
            },
            FixChange {
                disc_total: Some(Set::Set(2)),
                year: Some(Set::Set("1969".to_owned())),
                genres: Some(Set::Set(vec!["Rock".to_owned(), "Pop".to_owned()])),
                ..FixChange::default()
            },
            FixChange {
                front_cover: Some(Set::Set(CoverFrom::Folder)),
                ..FixChange::default()
            },
            FixChange {
                artists: Some(Set::Set(vec!["The Beatles".to_owned()])),
                album_artist: Some(Set::Set("The Beatles".to_owned())),
                ..FixChange::default()
            },
            FixChange {
                compilation: Some(Set::Set(true)),
                ..FixChange::default()
            },
        ];
        let wire: Vec<serde_json::Value> = changes
            .iter()
            .enumerate()
            .map(|(index, change)| {
                serde_json::json!({
                    "ref": format!("local:p{index}"),
                    "change": change,
                })
            })
            .collect();
        assert_eq!(
            wire[1]["change"],
            serde_json::json!({"albumArtist": {"set": "The Beatles"}})
        );
        assert_eq!(
            wire[4]["change"],
            serde_json::json!({"frontCover": {"set": {"source": "folder"}}})
        );
        assert_eq!(
            wire[2]["change"],
            serde_json::json!({"trackNumber": {"set": 3}, "trackTotal": {"set": 12}})
        );
        assert_eq!(
            wire[3]["change"],
            serde_json::json!({
                "discTotal": {"set": 2},
                "year": {"set": "1969"},
                "genres": {"set": ["Rock", "Pop"]},
            })
        );

        assert_eq!(
            wire[5]["change"],
            serde_json::json!({
                "artists": {"set": ["The Beatles"]},
                "albumArtist": {"set": "The Beatles"},
            })
        );

        assert_eq!(
            wire[6]["change"],
            serde_json::json!({"compilation": {"set": true}})
        );

        // Deserialized by the job's own types and checked by its own gate.
        let edits: Vec<EditDto> = serde_json::from_value(serde_json::Value::Array(wire))
            .expect("the job's DTO reads a fix's edits");
        TagEditing::default()
            .prepare("fix".to_owned(), edits)
            .expect("the job accepts them");
    }

    #[test]
    fn with_no_local_source_the_answer_is_empty() {
        let state = AppState::default();
        let answer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(read(&state))
            .unwrap();
        assert_eq!(answer, empty_answer());
        assert_eq!((answer.count, answer.computed_at), (0, 0));
        assert!(answer.issues.is_empty() && answer.ignored.is_empty());
    }

    // --- the answer ---

    #[test]
    fn the_answer_lists_ignored_issues_apart_and_counts_the_rest() {
        let computed = Computed {
            report: report(vec![
                issue("a", IssueKind::MissingTitle),
                issue("a", IssueKind::MissingArtist),
                issue("b", IssueKind::MissingTitle),
            ]),
            at: 5,
        };
        let ignores = [
            Ignore {
                subject: "a".to_owned(),
                kind: "missing_title".to_owned(),
            },
            // An ignore of an issue that does not exist changes nothing.
            Ignore {
                subject: "zzz".to_owned(),
                kind: "missing_title".to_owned(),
            },
        ];
        let answer = answer(&computed, &ignores);
        assert_eq!(answer.count, 2);
        assert_eq!(answer.issues.len(), 2);
        assert_eq!(answer.ignored.len(), 1);
        assert_eq!(answer.ignored[0].subject, "a");
        assert_eq!(answer.tracks, 7);
        assert_eq!(answer.computed_at, 5);
        assert_eq!(shown_count(&computed, &ignores), 2);

        // Un-ignoring brings it back.
        let all = super::answer(&computed, &[]);
        assert_eq!((all.count, all.ignored.len()), (3, 0));
    }

    #[test]
    fn a_hint_is_listed_apart_and_never_counted() {
        let computed = Computed {
            report: report(vec![
                issue("a", IssueKind::MissingTitle),
                issue("b", IssueKind::MaybeCompilation),
                issue("c", IssueKind::MaybeCompilation),
            ]),
            at: 5,
        };
        let ignores = [Ignore {
            subject: "c".to_owned(),
            kind: "maybe_compilation".to_owned(),
        }];
        let answer = answer(&computed, &ignores);
        let subjects = |issues: &[Issue]| -> Vec<String> {
            issues.iter().map(|issue| issue.subject.clone()).collect()
        };
        assert_eq!(subjects(&answer.issues), ["a"]);
        assert_eq!(subjects(&answer.hints), ["b"]);
        assert_eq!(subjects(&answer.ignored), ["c"]);
        assert_eq!((answer.count, shown_count(&computed, &ignores)), (1, 1));
    }
}
