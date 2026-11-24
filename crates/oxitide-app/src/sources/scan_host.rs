//! The Local scan host (V2-D8, V2-D23): one thread for the whole process that
//! runs the scanner, the index's write jobs and the volume poll. No `rusqlite`
//! call and no scan runs on an async runtime thread, and no lock is held across
//! a scan, a disk read or an announcement.
//!
//! A scan runs until it finishes its roots or is cancelled at its next file: by
//! a shutdown, or by the removal of a root it covers. Requests that arrive while
//! it runs merge into exactly one follow-up scan. Changes reach the app through
//! the announce callback at most four times a second, and the last change is
//! never held back.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use oxitide_core::SourceActivity;
use oxitide_local::index::{ForgetReport, Index};
use oxitide_local::scan::{self, ScanObserver, ScanOptions, ScanPhase, ScanProgress, ScanReport};
use oxitide_local::volume::{LibraryRoot, VolumeId, VolumeLookup};
use tokio::sync::oneshot;

use super::local::LocalSource;

/// How often the library folders' volumes are checked (V2-D7).
pub const POLL_INTERVAL: Duration = Duration::from_secs(15);
/// The shortest gap between two announcements: four a second.
pub const EVENT_INTERVAL: Duration = Duration::from_millis(250);
/// How long a shutdown waits for the thread before the process exit ends it.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(1);

const STOPPED: &str = "the local library's scan thread has stopped";

/// A library folder as the host keys it: its volume and its path inside it.
pub type RootKey = (VolumeId, String);

pub fn root_key(root: &LibraryRoot) -> RootKey {
    (root.volume.clone(), root.path_in_volume.clone())
}

/// The roots one scan covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    All,
    Roots(Vec<RootKey>),
}

impl Scope {
    fn merge(self, other: Scope) -> Scope {
        match (self, other) {
            (Scope::All, _) | (_, Scope::All) => Scope::All,
            (Scope::Roots(mut keys), Scope::Roots(more)) => {
                for key in more {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                Scope::Roots(keys)
            }
        }
    }
}

/// Runs one scan. The app uses [`FilesystemScan`]; tests substitute a runner
/// that never touches a file.
pub trait ScanRunner: Send + Sync {
    fn scan(
        &self,
        index: &Index,
        roots: &[LibraryRoot],
        lookup: &dyn VolumeLookup,
        options: &ScanOptions,
        observer: &mut dyn ScanObserver,
    ) -> ScanReport;
}

/// The real scanner (`oxitide_local::scan::scan`).
pub struct FilesystemScan;

impl ScanRunner for FilesystemScan {
    fn scan(
        &self,
        index: &Index,
        roots: &[LibraryRoot],
        lookup: &dyn VolumeLookup,
        options: &ScanOptions,
        observer: &mut dyn ScanObserver,
    ) -> ScanReport {
        scan::scan(index, roots, lookup, options, observer)
    }
}

enum Job {
    Scan(Scope),
    ForgetRoot {
        root: LibraryRoot,
        reply: oneshot::Sender<Result<ForgetReport, String>>,
    },
    ForgetMissing {
        reply: oneshot::Sender<Result<ForgetReport, String>>,
    },
    /// Work on the index, run on the scan thread between scans (`ScanHost::exclusive`).
    Exclusive(Box<dyn FnOnce(&Index) + Send>),
}

/// What the handle changes while the thread is busy with a scan.
#[derive(Default)]
struct Control {
    stop: AtomicBool,
    /// Roots being removed. A scan that covers one stops at its next file.
    removing: Mutex<Vec<RootKey>>,
}

impl Control {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn covers_removal(&self, keys: &[RootKey]) -> bool {
        lock(&self.removing).iter().any(|key| keys.contains(key))
    }

    fn unmark(&self, key: &RootKey) {
        lock(&self.removing).retain(|removing| removing != key);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Keeps a tag write job (V2-D33) and a scan apart, in both directions, without
/// holding the scan thread for the job: a job waits for a running scan to end,
/// and a scan that is due while a job runs waits for the job. A job claims the
/// gate before it waits, so a scan that arrives meanwhile does not start and
/// starve it.
///
/// Without this a scan could read a file just before the job replaces it and
/// commit the old tags over the job's own index update, and the library would
/// show the old tags until the next scan of that folder.
#[derive(Default)]
pub struct WriteGate {
    state: Mutex<GateState>,
    changed: std::sync::Condvar,
}

#[derive(Default)]
struct GateState {
    scanning: bool,
    writing: bool,
}

/// How often a waiter looks again; a notification wakes it sooner.
const GATE_STEP: Duration = Duration::from_millis(100);

/// A job's claim on the gate. Dropping it lets scans start again.
pub struct WriteClaim {
    gate: Arc<WriteGate>,
}

impl WriteClaim {
    /// Whether a scan is running now, so [`WriteClaim::wait_for_scan`] would wait.
    pub fn scan_running(&self) -> bool {
        lock(&self.gate.state).scanning
    }

    /// Blocks until no scan is running. A plain thread only.
    pub fn wait_for_scan(&self) {
        let mut state = lock(&self.gate.state);
        while state.scanning {
            state = self
                .gate
                .changed
                .wait_timeout(state, GATE_STEP)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }
}

impl Drop for WriteClaim {
    fn drop(&mut self) {
        lock(&self.gate.state).writing = false;
        self.gate.changed.notify_all();
    }
}

/// A scan's hold on the gate. Dropping it lets a waiting job start.
struct ScanHold {
    gate: Arc<WriteGate>,
}

impl Drop for ScanHold {
    fn drop(&mut self) {
        lock(&self.gate.state).scanning = false;
        self.gate.changed.notify_all();
    }
}

impl WriteGate {
    /// Claims the gate for a job, or `None` when another job holds it.
    pub fn claim(self: &Arc<Self>) -> Option<WriteClaim> {
        let mut state = lock(&self.state);
        if state.writing {
            return None;
        }
        state.writing = true;
        Some(WriteClaim {
            gate: Arc::clone(self),
        })
    }

    /// Starts a scan once no job holds the gate. `None` when `stopping` turned
    /// true while it waited: the scan thread is ending.
    fn begin_scan(self: &Arc<Self>, stopping: impl Fn() -> bool) -> Option<ScanHold> {
        let mut state = lock(&self.state);
        while state.writing {
            if stopping() {
                return None;
            }
            state = self
                .changed
                .wait_timeout(state, GATE_STEP)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        state.scanning = true;
        Some(ScanHold {
            gate: Arc::clone(self),
        })
    }
}

/// What the host thread needs from the app.
pub struct HostConfig {
    /// The source the host reports to. Weak, so the source (which owns the
    /// host) can be dropped without a reference cycle.
    pub source: Weak<LocalSource>,
    pub index: Arc<Index>,
    pub lookup: Arc<dyn VolumeLookup + Send + Sync>,
    pub runner: Arc<dyn ScanRunner>,
    /// Tells the app the Local source changed; the host calls it at most four
    /// times a second.
    pub announce: Arc<dyn Fn() + Send + Sync>,
    /// How often the folders' volumes are checked. The app uses
    /// [`POLL_INTERVAL`]; a test shortens it.
    pub poll_interval: Duration,
    /// Whether the scan thread drops to background priority. The app does. A
    /// test keeps normal priority, so the OS scheduler is not part of its timing.
    pub lower_priority: bool,
}

/// The handle to the process's one scan thread.
pub struct ScanHost {
    jobs: Mutex<Option<Sender<Job>>>,
    control: Arc<Control>,
    exited: Mutex<Option<Receiver<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Weak: the host must not keep `local.db` open once its thread has ended
    /// (removing Local deletes the file).
    index: Weak<Index>,
    gate: Arc<WriteGate>,
}

impl ScanHost {
    pub fn start(config: HostConfig) -> io::Result<Self> {
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let (exit_tx, exit_rx) = mpsc::channel::<()>();
        let control = Arc::new(Control::default());
        let thread_control = Arc::clone(&control);
        let background = config.lower_priority;
        let index = Arc::downgrade(&config.index);
        let gate = Arc::new(WriteGate::default());
        let thread_gate = Arc::clone(&gate);
        let thread = thread::Builder::new()
            .name("oxitide-local-scan".to_owned())
            .spawn(move || {
                // Dropped when the thread returns: what `shutdown` waits for.
                let _exit = exit_tx;
                if background {
                    lower_priority();
                }
                Core::new(config, thread_control, thread_gate).run(jobs_rx);
            })?;
        Ok(Self {
            jobs: Mutex::new(Some(jobs_tx)),
            control,
            exited: Mutex::new(Some(exit_rx)),
            thread: Mutex::new(Some(thread)),
            index,
            gate,
        })
    }

    /// The index the host scans into, while the host's thread still has it. A tag
    /// write job records its files here while it holds the [`WriteGate`], so no
    /// scan runs beside it.
    pub fn index(&self) -> Option<Arc<Index>> {
        self.index.upgrade()
    }

    /// The gate between scans and tag write jobs.
    pub fn gate(&self) -> &Arc<WriteGate> {
        &self.gate
    }

    /// Queues a scan. A request that arrives during a scan becomes one
    /// follow-up, however many arrive.
    pub fn request(&self, scope: Scope) -> Result<(), String> {
        self.send(Job::Scan(scope))
    }

    /// Removes one library folder's locations from the index. A scan that
    /// covers the folder stops at its next file, and the removal runs once the
    /// thread is free.
    pub async fn forget_root(&self, root: LibraryRoot) -> Result<ForgetReport, String> {
        let key = root_key(&root);
        lock(&self.control.removing).push(key.clone());
        let (reply, answer) = oneshot::channel();
        if let Err(error) = self.send(Job::ForgetRoot { root, reply }) {
            // The thread never saw the job, so nothing will clear the mark.
            self.control.unmark(&key);
            return Err(error);
        }
        answer.await.unwrap_or_else(|_| Err(STOPPED.to_owned()))
    }

    /// Removes the unavailable locations and the tracks left with none.
    pub async fn forget_missing(&self) -> Result<ForgetReport, String> {
        let (reply, answer) = oneshot::channel();
        self.send(Job::ForgetMissing { reply })?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.to_owned()))
    }

    /// Runs `work` on the index on the scan thread, between scans, and returns its
    /// answer. No scan runs while it does, so what it decides on is what it changes
    /// (a forget that also drops dangling favorites, V2-D31).
    pub async fn exclusive<R, F>(&self, work: F) -> Result<R, String>
    where
        R: Send + 'static,
        F: FnOnce(&Index) -> R + Send + 'static,
    {
        let (reply, answer) = oneshot::channel();
        self.send(Job::Exclusive(Box::new(move |index: &Index| {
            let _ = reply.send(work(index));
        })))?;
        answer.await.map_err(|_| STOPPED.to_owned())
    }

    /// Stops the thread. A running scan is cancelled at its next file. Waits up
    /// to [`SHUTDOWN_WAIT`] and reports whether the thread ended in that time. A
    /// thread stuck in a disk read is left to the process exit rather than
    /// holding it.
    pub fn shutdown(&self) -> bool {
        self.shutdown_within(SHUTDOWN_WAIT)
    }

    fn shutdown_within(&self, wait: Duration) -> bool {
        self.control.stop.store(true, Ordering::SeqCst);
        // Closing the queue wakes the thread at once.
        drop(lock(&self.jobs).take());
        let Some(exited) = lock(&self.exited).take() else {
            return lock(&self.thread).is_none();
        };
        // The thread drops its exit sender as its last act, so a disconnect means
        // the join that follows is immediate.
        let ended = !matches!(exited.recv_timeout(wait), Err(RecvTimeoutError::Timeout));
        if ended {
            if let Some(thread) = lock(&self.thread).take() {
                let _ = thread.join();
            }
        }
        ended
    }

    /// Blocks until the thread has ended. Tests call it after a shutdown, so they
    /// end without a clock.
    #[cfg(test)]
    fn wait_exit(&self) {
        if let Some(thread) = lock(&self.thread).take() {
            let _ = thread.join();
        }
    }

    fn send(&self, job: Job) -> Result<(), String> {
        match lock(&self.jobs).as_ref() {
            Some(jobs) => jobs.send(job).map_err(|_| STOPPED.to_owned()),
            None => Err(STOPPED.to_owned()),
        }
    }
}

impl Drop for ScanHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Spaces announcements at least [`EVENT_INTERVAL`] apart. A change inside the
/// gap is held and announced when the gap ends, so the last change is always
/// sent.
#[derive(Default)]
struct EventGate {
    last: Option<Instant>,
    waiting: bool,
}

impl EventGate {
    /// Whether to announce now. A request inside the gap is held for [`due`].
    fn request(&mut self, now: Instant) -> bool {
        if self.in_gap(now) {
            self.waiting = true;
            return false;
        }
        self.last = Some(now);
        self.waiting = false;
        true
    }

    /// The held announcement, once its gap has passed.
    fn due(&mut self, now: Instant) -> bool {
        if !self.waiting || self.in_gap(now) {
            return false;
        }
        self.request(now)
    }

    fn deadline(&self) -> Option<Instant> {
        if self.waiting {
            self.last.map(|last| last + EVENT_INTERVAL)
        } else {
            None
        }
    }

    fn in_gap(&self, now: Instant) -> bool {
        matches!(self.last, Some(last) if now.saturating_duration_since(last) < EVENT_INTERVAL)
    }
}

/// The source's activity for one scanner progress report (V2-D36).
fn activity_of(progress: ScanProgress) -> SourceActivity {
    match progress.phase {
        ScanPhase::Tags => SourceActivity::Scanning {
            done: saturate(progress.done),
            total: saturate(progress.total),
        },
        ScanPhase::Keys => SourceActivity::Indexing {
            count: saturate(progress.done),
        },
    }
}

fn saturate(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// What one volume check found.
#[derive(Default)]
struct Poll {
    /// A volume came or went, so the visible state may have moved.
    changed: bool,
    /// Roots whose volume came back: each gets one scan.
    returned: Vec<RootKey>,
}

/// Checks each configured root's volume, reading no file. A volume that left
/// marks its root's locations unavailable (V2-D7); one that came back is
/// returned for a scan. The first look at a root sets its baseline and changes
/// nothing.
fn poll_volumes(
    source: &LocalSource,
    index: &Index,
    lookup: &dyn VolumeLookup,
    presence: &mut HashMap<RootKey, bool>,
) -> Poll {
    let mut poll = Poll::default();
    let roots = source.roots();
    presence.retain(|key, _| roots.iter().any(|root| &root_key(root) == key));
    for root in &roots {
        let key = root_key(root);
        let found = match lookup.find(&root.volume) {
            Ok(found) => found,
            // A failed OS query says nothing about the drive.
            Err(_) => continue,
        };
        let present = found.is_some();
        source.note_volume(root, found.as_ref());
        match presence.insert(key.clone(), present) {
            None => {}
            Some(was) if was == present => {}
            Some(_) if !present => {
                poll.changed = true;
                if let Err(error) = index.set_root_available(root, false) {
                    tracing::warn!("cannot mark a library folder unavailable: {error}");
                }
            }
            Some(_) => {
                poll.changed = true;
                poll.returned.push(key);
            }
        }
    }
    poll
}

/// The scan thread's state. Only the thread touches it.
struct Core {
    source: Weak<LocalSource>,
    index: Arc<Index>,
    lookup: Arc<dyn VolumeLookup + Send + Sync>,
    runner: Arc<dyn ScanRunner>,
    announce: Arc<dyn Fn() + Send + Sync>,
    control: Arc<Control>,
    writes: Arc<WriteGate>,
    /// The one follow-up scan, when requests arrived during a scan.
    pending: Option<Scope>,
    presence: HashMap<RootKey, bool>,
    poll_interval: Duration,
    next_poll: Instant,
    gate: EventGate,
}

impl Core {
    fn new(config: HostConfig, control: Arc<Control>, gate: Arc<WriteGate>) -> Self {
        let poll_interval = config.poll_interval;
        let mut core = Self {
            source: config.source,
            index: config.index,
            lookup: config.lookup,
            runner: config.runner,
            announce: config.announce,
            control,
            writes: gate,
            pending: None,
            presence: HashMap::new(),
            poll_interval,
            next_poll: Instant::now() + poll_interval,
            gate: EventGate::default(),
        };
        if let Some(source) = core.source.upgrade() {
            poll_volumes(
                &source,
                &core.index,
                core.lookup.as_ref(),
                &mut core.presence,
            );
            core.refresh_counts(&source);
        }
        core
    }

    fn run(mut self, jobs: Receiver<Job>) {
        loop {
            if self.pending.is_none() {
                match jobs.recv_timeout(self.wake_in(Instant::now())) {
                    Ok(job) => self.accept(job),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            while let Ok(job) = jobs.try_recv() {
                self.accept(job);
            }
            if self.control.stopping() || self.source.strong_count() == 0 {
                return;
            }
            self.tick(Instant::now());
            if let Some(scope) = self.pending.take() {
                self.scan(scope);
            }
        }
    }

    fn wake_in(&self, now: Instant) -> Duration {
        let next = match self.gate.deadline() {
            Some(due) => due.min(self.next_poll),
            None => self.next_poll,
        };
        next.saturating_duration_since(now)
    }

    fn accept(&mut self, job: Job) {
        match job {
            Job::Scan(scope) => self.queue(scope),
            Job::ForgetRoot { root, reply } => {
                let result = self.forget_root(&root);
                let _ = reply.send(result);
            }
            Job::ForgetMissing { reply } => {
                let result = self.forget_missing();
                let _ = reply.send(result);
            }
            Job::Exclusive(work) => work(self.index.as_ref()),
        }
    }

    fn queue(&mut self, scope: Scope) {
        self.pending = Some(match self.pending.take() {
            Some(pending) => pending.merge(scope),
            None => scope,
        });
    }

    fn tick(&mut self, now: Instant) {
        if now >= self.next_poll {
            self.next_poll = now + self.poll_interval;
            if let Some(source) = self.source.upgrade() {
                let poll = poll_volumes(
                    &source,
                    &self.index,
                    self.lookup.as_ref(),
                    &mut self.presence,
                );
                for key in poll.returned {
                    self.queue(Scope::Roots(vec![key]));
                }
                if poll.changed {
                    self.signal_at(now);
                }
            }
        }
        if self.gate.due(now) {
            (self.announce)();
        }
    }

    fn signal_at(&mut self, now: Instant) {
        if self.gate.request(now) {
            (self.announce)();
        }
    }

    fn scan(&mut self, scope: Scope) {
        let Some(source) = self.source.upgrade() else {
            return;
        };
        // A tag write job holds the gate while it rewrites files and their rows:
        // the scan starts after it, never beside it.
        let control = Arc::clone(&self.control);
        let Some(_scanning) = self.writes.begin_scan(move || control.stopping()) else {
            return;
        };
        let roots = source.scan_roots(&scope);
        if roots.is_empty() {
            return;
        }
        let covered: Vec<RootKey> = roots.iter().map(root_key).collect();
        // A root's presence is recorded before its walk, so a root that is
        // absent now is seen when it comes back.
        for root in &roots {
            if let Ok(found) = self.lookup.find(&root.volume) {
                source.note_volume(root, found.as_ref());
                self.presence.insert(root_key(root), found.is_some());
            }
        }
        let options = ScanOptions {
            prefer_folder_art: source.prefer_folder_art(),
            ..ScanOptions::default()
        };
        source.set_activity(SourceActivity::Scanning { done: 0, total: 0 });
        self.signal_at(Instant::now());

        let mut returned = Vec::new();
        let report = {
            let mut watch = Watch {
                source: &source,
                index: self.index.as_ref(),
                lookup: self.lookup.as_ref(),
                control: &self.control,
                announce: self.announce.as_ref(),
                gate: &mut self.gate,
                presence: &mut self.presence,
                poll_interval: self.poll_interval,
                next_poll: &mut self.next_poll,
                returned: &mut returned,
                covered: &covered,
            };
            self.runner.scan(
                self.index.as_ref(),
                &roots,
                self.lookup.as_ref(),
                &options,
                &mut watch,
            )
        };
        for key in returned {
            self.queue(Scope::Roots(vec![key]));
        }
        source.set_activity(SourceActivity::None);
        self.refresh_counts(&source);
        // Tag health recomputes after a scan that changed the index (and after the first
        // scan of the run, whatever it found).
        source.scan_finished(report.added + report.updated + report.removed > 0);
        tracing::info!(
            seen = report.seen,
            added = report.added,
            updated = report.updated,
            removed = report.removed,
            failed = report.failed,
            cancelled = report.cancelled,
            "local library scan finished"
        );
        if let Some(error) = &report.error {
            tracing::warn!("local library scan stopped: {error}");
        }
        // A scan that a removal cancelled is run again for what it still covers;
        // the removed folder drops out, because the roots are read afresh.
        if report.cancelled && !self.control.stopping() {
            self.queue(scope);
        }
        self.signal_at(Instant::now());
    }

    fn forget_root(&mut self, root: &LibraryRoot) -> Result<ForgetReport, String> {
        let result = self.index.forget_root(root).map_err(|error| {
            format!(
                "cannot remove the library folder {}: {error}",
                describe(root)
            )
        });
        self.control.unmark(&root_key(root));
        self.presence.remove(&root_key(root));
        if let Some(source) = self.source.upgrade() {
            self.refresh_counts(&source);
            source.index_changed();
        }
        self.signal_at(Instant::now());
        result
    }

    fn forget_missing(&mut self) -> Result<ForgetReport, String> {
        let result = self
            .index
            .forget_missing()
            .map_err(|error| format!("cannot forget the missing tracks: {error}"));
        if let Some(source) = self.source.upgrade() {
            self.refresh_counts(&source);
            source.index_changed();
        }
        self.signal_at(Instant::now());
        result
    }

    /// The indexed files under each configured root, for the folder list. A
    /// root whose rows cannot be read keeps the count it had.
    fn refresh_counts(&self, source: &LocalSource) {
        source.set_file_counts(root_file_counts(&self.index, &source.roots()));
    }
}

/// The indexed files under each root, keyed as the folder list keys them. A root whose
/// rows cannot be read is left out, so its count stays as it was.
pub fn root_file_counts(index: &Index, roots: &[LibraryRoot]) -> Vec<(RootKey, u64)> {
    roots
        .iter()
        .filter_map(|root| {
            let files = index.root_locations(root).ok()?.len();
            Some((root_key(root), u64::try_from(files).unwrap_or(u64::MAX)))
        })
        .collect()
}

fn describe(root: &LibraryRoot) -> String {
    if root.path_in_volume.is_empty() {
        "at the root of its drive".to_owned()
    } else {
        format!("\"{}\"", root.path_in_volume)
    }
}

/// The scanner's observer during one scan: it reports progress, and between
/// files it runs the due volume check, flushes a held announcement and says
/// whether the scan must stop.
struct Watch<'a> {
    source: &'a LocalSource,
    index: &'a Index,
    lookup: &'a dyn VolumeLookup,
    control: &'a Control,
    announce: &'a (dyn Fn() + Send + Sync),
    gate: &'a mut EventGate,
    presence: &'a mut HashMap<RootKey, bool>,
    poll_interval: Duration,
    next_poll: &'a mut Instant,
    returned: &'a mut Vec<RootKey>,
    covered: &'a [RootKey],
}

impl ScanObserver for Watch<'_> {
    fn progress(&mut self, progress: ScanProgress) {
        self.source.set_activity(activity_of(progress));
        if self.gate.request(Instant::now()) {
            (self.announce)();
        }
    }

    fn cancelled(&mut self) -> bool {
        let now = Instant::now();
        if now >= *self.next_poll {
            *self.next_poll = now + self.poll_interval;
            let poll = poll_volumes(self.source, self.index, self.lookup, self.presence);
            self.returned.extend(poll.returned);
            if poll.changed && self.gate.request(now) {
                (self.announce)();
            }
        }
        if self.gate.due(now) {
            (self.announce)();
        }
        self.control.stopping() || self.control.covers_removal(self.covered)
    }
}

/// Lowers the calling thread to the lowest background priority the OS offers
/// (V2-D8). Windows: background mode, which lowers CPU, disk and memory
/// priority of this thread. Linux: nice 19 and the idle I/O class, both set on
/// this thread only (Linux applies per-thread nice and ioprio to a thread id).
fn lower_priority() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        // SAFETY: `GetCurrentThread` is a pseudo-handle valid in the calling thread.
        let result = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        if let Err(error) = result {
            tracing::warn!("the scan thread keeps its normal priority: {error}");
        }
    }
    #[cfg(target_os = "linux")]
    {
        const IOPRIO_WHO_PROCESS: libc::c_long = 1;
        const IOPRIO_CLASS_IDLE: libc::c_long = 3;
        const IOPRIO_CLASS_SHIFT: libc::c_long = 13;
        // SAFETY: `gettid` takes no arguments and cannot fail.
        let tid = unsafe { libc::syscall(libc::SYS_gettid) };
        // SAFETY: plain syscalls and libc calls with integer arguments; the
        // thread id names this thread only.
        unsafe {
            if libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, 19) != 0 {
                tracing::warn!(
                    "the scan thread keeps its CPU priority: {}",
                    std::io::Error::last_os_error()
                );
            }
            let ioprio = IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT;
            if libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, tid, ioprio) != 0 {
                tracing::warn!(
                    "the scan thread keeps its disk priority: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, millis: u64) -> Instant {
        base + Duration::from_millis(millis)
    }

    #[test]
    fn scopes_merge_into_one_and_all_absorbs_the_rest() {
        let a = (VolumeId::from_stored("linux-uuid:a"), "Music".to_owned());
        let b = (VolumeId::from_stored("linux-uuid:b"), "Music".to_owned());
        assert_eq!(
            Scope::Roots(vec![a.clone()]).merge(Scope::Roots(vec![b.clone(), a.clone()])),
            Scope::Roots(vec![a.clone(), b.clone()]),
            "keys keep their first order and never repeat"
        );
        assert_eq!(Scope::Roots(vec![a]).merge(Scope::All), Scope::All);
    }

    #[test]
    fn a_scan_waits_for_a_tag_job_and_a_job_waits_for_a_scan() {
        use std::sync::atomic::AtomicBool;

        let gate = Arc::new(WriteGate::default());

        // A scan that is due while a job holds the gate does not start.
        let claim = gate.claim().expect("the gate is free");
        assert!(gate.claim().is_none(), "one job at a time");
        let started = Arc::new(AtomicBool::new(false));
        let waiting = {
            let (gate, started) = (Arc::clone(&gate), Arc::clone(&started));
            thread::spawn(move || {
                let hold = gate.begin_scan(|| false);
                started.store(true, Ordering::SeqCst);
                drop(hold);
            })
        };
        thread::sleep(Duration::from_millis(250));
        assert!(
            !started.load(Ordering::SeqCst),
            "the scan waits for the job"
        );
        drop(claim);
        waiting.join().unwrap();
        assert!(
            started.load(Ordering::SeqCst),
            "and starts when the job ends"
        );

        // A job claims the gate at once, and waits for the scan that is running.
        let scan = gate.begin_scan(|| false).expect("no job holds the gate");
        let claim = gate
            .claim()
            .expect("a running scan does not refuse the claim");
        assert!(claim.scan_running());
        let ended = Arc::new(AtomicBool::new(false));
        let job = {
            let ended = Arc::clone(&ended);
            thread::spawn(move || {
                claim.wait_for_scan();
                ended.store(true, Ordering::SeqCst);
            })
        };
        thread::sleep(Duration::from_millis(250));
        assert!(!ended.load(Ordering::SeqCst), "the job waits for the scan");
        drop(scan);
        job.join().unwrap();
        assert!(ended.load(Ordering::SeqCst));

        // A scan that waits for a job gives up when the thread is stopping.
        let claim = gate.claim().unwrap();
        assert!(gate.begin_scan(|| true).is_none());
        drop(claim);
    }

    #[test]
    fn the_gate_announces_at_most_four_times_in_any_second() {
        let base = Instant::now();
        let mut gate = EventGate::default();
        let mut announced = Vec::new();
        // A burst of progress every 4 ms for a full second, plus the ticks the
        // thread would make between them.
        for step in 0..=250_u64 {
            let now = at(base, step * 4);
            if gate.request(now) {
                announced.push(now);
            }
            if gate.due(now) {
                announced.push(now);
            }
        }
        for window in 0..=1000_u64 {
            let start = at(base, window);
            let end = at(base, window + 1000);
            let count = announced
                .iter()
                .filter(|t| **t >= start && **t < end)
                .count();
            assert!(
                count <= 4,
                "{count} announcements in the second from {window} ms"
            );
        }
    }

    #[test]
    fn a_change_inside_the_gap_is_announced_when_the_gap_ends() {
        let base = Instant::now();
        let mut gate = EventGate::default();
        assert!(gate.request(base), "the first change is announced at once");
        assert!(!gate.request(at(base, 100)), "inside the gap it waits");
        assert!(!gate.due(at(base, 200)), "still inside the gap");
        assert!(
            gate.due(at(base, 250)),
            "the held change goes out at the gap's end"
        );
        assert!(!gate.due(at(base, 500)), "and nothing is pending after it");
        assert_eq!(gate.deadline(), None);
    }

    #[test]
    fn progress_maps_to_scanning_then_indexing() {
        assert_eq!(
            activity_of(ScanProgress {
                phase: ScanPhase::Tags,
                done: 12,
                total: 0,
            }),
            SourceActivity::Scanning { done: 12, total: 0 },
            "while the walk is still discovering files, the total is 0"
        );
        assert_eq!(
            activity_of(ScanProgress {
                phase: ScanPhase::Keys,
                done: 7,
                total: 40,
            }),
            SourceActivity::Indexing { count: 7 }
        );
        assert_eq!(saturate(u64::MAX), u32::MAX);
    }
}

#[cfg(test)]
mod host {
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
    use std::sync::Mutex;

    use oxitide_core::Source;
    use oxitide_local::index::{Index, LocationKey, NewLocation};
    use oxitide_local::scan::ScanReport;
    use oxitide_local::tags::FileTags;
    use oxitide_local::volume::VolumeKind;

    use super::super::local::testing::{drive, folder, temp_dir, FakeLookup, DISK, USB};
    use super::super::local::{root_id, LocalLibrary, LocalSource};
    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    /// A scan that reports each start and runs until released. It polls for
    /// cancellation between releases, as the real scanner does between files.
    struct GatedScan {
        runs: Mutex<Vec<Vec<LibraryRoot>>>,
        started: Mutex<Sender<()>>,
        release: Mutex<Receiver<()>>,
    }

    impl ScanRunner for GatedScan {
        fn scan(
            &self,
            _index: &Index,
            roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            self.runs.lock().unwrap().push(roots.to_vec());
            let _ = self.started.lock().unwrap().send(());
            loop {
                if observer.cancelled() {
                    return ScanReport {
                        cancelled: true,
                        ..ScanReport::default()
                    };
                }
                match self
                    .release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_millis(5))
                {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => return ScanReport::default(),
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        }
    }

    /// A scan that ignores cancellation and blocks until its channel closes,
    /// like a read stuck on a dying disk.
    struct StuckScan {
        started: Mutex<Sender<()>>,
        never: Mutex<Receiver<()>>,
    }

    impl ScanRunner for StuckScan {
        fn scan(
            &self,
            _index: &Index,
            _roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            _observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            let _ = self.started.lock().unwrap().send(());
            let _ = self.never.lock().unwrap().recv();
            ScanReport::default()
        }
    }

    struct Rig {
        dir: std::path::PathBuf,
        lookup: Arc<FakeLookup>,
        source: Arc<LocalSource>,
        index: Arc<Index>,
        host: Option<ScanHost>,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let dir = temp_dir(name);
            let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
            let lookup = FakeLookup::with(vec![
                drive(USB, "E:/", VolumeKind::Removable),
                drive(DISK, "C:/", VolumeKind::Internal),
            ]);
            let source = Arc::new(LocalSource::new(lookup.clone()));
            let catalog = oxitide_local::catalog::LocalCatalog::new(
                Arc::clone(&index),
                lookup.clone(),
                Vec::new(),
            )
            .unwrap();
            source.attach(
                LocalLibrary { catalog },
                oxitide_local::index::OpenStatus::Ready,
            );
            Self {
                dir,
                lookup,
                source,
                index,
                host: None,
            }
        }

        fn start(&mut self, runner: Arc<dyn ScanRunner>) {
            self.start_with(runner, POLL_INTERVAL, Arc::new(|| {}));
        }

        /// Starts the host with a poll interval, and with an announcement the
        /// test can watch.
        fn start_with(
            &mut self,
            runner: Arc<dyn ScanRunner>,
            poll_interval: Duration,
            announce: Arc<dyn Fn() + Send + Sync>,
        ) {
            self.host = Some(self.spawn(runner, poll_interval, announce));
        }

        /// Starts the host and installs it in the source, as the app does, so the
        /// source's own commands reach it.
        fn install_with(
            &mut self,
            runner: Arc<dyn ScanRunner>,
            poll_interval: Duration,
            announce: Arc<dyn Fn() + Send + Sync>,
        ) {
            let host = self.spawn(runner, poll_interval, announce);
            assert!(
                self.source.install_host(host).is_ok(),
                "the host is installed once"
            );
        }

        fn spawn(
            &self,
            runner: Arc<dyn ScanRunner>,
            poll_interval: Duration,
            announce: Arc<dyn Fn() + Send + Sync>,
        ) -> ScanHost {
            ScanHost::start(HostConfig {
                source: Arc::downgrade(&self.source),
                index: Arc::clone(&self.index),
                lookup: self.lookup.clone(),
                runner,
                announce,
                poll_interval,
                lower_priority: false,
            })
            .unwrap()
        }

        fn host(&self) -> &ScanHost {
            self.source
                .host()
                .or(self.host.as_ref())
                .expect("the host is started")
        }

        fn file(&self, root: &LibraryRoot, name: &str, key: u128) {
            let location = LocationKey {
                root: root.clone(),
                relative_path: name.to_owned(),
            };
            self.index
                .add_location(NewLocation {
                    location: location.clone(),
                    size: 1,
                    mtime: 1,
                    tags: FileTags::default(),
                    art: None,
                })
                .unwrap();
            self.index
                .attach_audio_key(oxitide_local::index::KeyedLocation {
                    location,
                    key: oxitide_local::audio_key::AudioKey::Packets(key),
                    tags: FileTags::default(),
                })
                .unwrap();
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if let Some(host) = self.host.take() {
                host.shutdown();
            }
            self.source.shutdown();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn key(root: &LibraryRoot) -> RootKey {
        root_key(root)
    }

    fn gated() -> (Arc<GatedScan>, Receiver<()>, Sender<()>) {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let scan = Arc::new(GatedScan {
            runs: Mutex::new(Vec::new()),
            started: Mutex::new(started_tx),
            release: Mutex::new(release_rx),
        });
        (scan, started_rx, release_tx)
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// A scan that finishes at once and reports the roots it was given.
    struct Recorder {
        runs: Mutex<Sender<Vec<LibraryRoot>>>,
    }

    impl ScanRunner for Recorder {
        fn scan(
            &self,
            _index: &Index,
            roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            _observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            let _ = self.runs.lock().unwrap().send(roots.to_vec());
            ScanReport::default()
        }
    }

    const BURST: u64 = 500;

    /// A scan that reports a burst of progress through the observer and finishes.
    struct Burst;

    impl ScanRunner for Burst {
        fn scan(
            &self,
            _index: &Index,
            _roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            for done in 0..BURST {
                observer.progress(ScanProgress {
                    phase: ScanPhase::Tags,
                    done,
                    total: BURST,
                });
            }
            ScanReport::default()
        }
    }

    /// Waits, bounded, for a condition the host's thread is expected to make true.
    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + WAIT;
        while !condition() {
            assert!(Instant::now() < deadline, "the condition never came true");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_volume_poll_of_a_running_host_scans_a_returning_root_exactly_once() {
        let mut rig = Rig::new("poll-host");
        let music = folder(USB, "Music");
        rig.file(&music, "one.flac", 1);
        rig.source.set_roots(vec![music.clone()]);
        let (runs_tx, runs_rx) = mpsc::channel();
        rig.start_with(
            Arc::new(Recorder {
                runs: Mutex::new(runs_tx),
            }),
            Duration::from_millis(5),
            Arc::new(|| {}),
        );
        rig.host().request(Scope::All).unwrap();
        assert_eq!(runs_rx.recv_timeout(WAIT).unwrap(), vec![music.clone()]);

        rig.lookup.detach(USB);
        wait_until(|| !rig.index.root_locations(&music).unwrap()[0].available);
        rig.lookup.attach(drive(USB, "F:/", VolumeKind::Removable));
        assert_eq!(
            runs_rx.recv_timeout(WAIT).unwrap(),
            vec![music.clone()],
            "the returning root is scanned"
        );
        // Several poll intervals pass; the root is not asked for again.
        std::thread::sleep(Duration::from_millis(60));
        assert!(runs_rx.try_recv().is_err(), "and only once");
        rig.host().shutdown();
        rig.host().wait_exit();
    }

    #[test]
    fn a_burst_of_progress_is_announced_a_few_times_and_the_end_of_the_scan_is_last() {
        let mut rig = Rig::new("burst");
        rig.source.set_roots(vec![folder(USB, "A")]);
        let seen: Arc<Mutex<Vec<SourceActivity>>> = Arc::new(Mutex::new(Vec::new()));
        let (source, log) = (Arc::clone(&rig.source), Arc::clone(&seen));
        rig.start_with(
            Arc::new(Burst),
            POLL_INTERVAL,
            Arc::new(move || log.lock().unwrap().push(source.activity())),
        );
        rig.host().request(Scope::All).unwrap();
        wait_until(|| seen.lock().unwrap().last() == Some(&SourceActivity::None));
        let announced = seen.lock().unwrap().len();
        assert!(
            announced < BURST as usize,
            "{announced} announcements for {BURST} progress reports"
        );
        rig.host().shutdown();
        rig.host().wait_exit();
    }

    /// A scan that finishes at once and reads nothing.
    struct Quiet;

    impl ScanRunner for Quiet {
        fn scan(
            &self,
            _index: &Index,
            _roots: &[LibraryRoot],
            _lookup: &dyn VolumeLookup,
            _options: &ScanOptions,
            _observer: &mut dyn ScanObserver,
        ) -> ScanReport {
            ScanReport::default()
        }
    }

    #[test]
    fn a_removed_folder_is_forgotten_before_the_config_drops_it() {
        let mut rig = Rig::new("remove-ok");
        let (a, b, c) = (folder(USB, "A"), folder(USB, "B"), folder(USB, "C"));
        rig.file(&a, "one.flac", 1);
        rig.file(&a, "two.flac", 2);
        rig.file(&b, "three.flac", 3);
        rig.source.set_roots(vec![a.clone(), b.clone(), c.clone()]);
        rig.install_with(Arc::new(Quiet), POLL_INTERVAL, Arc::new(|| {}));

        let seen = Arc::new(Mutex::new(None));
        let (source, index, record) = (
            Arc::clone(&rig.source),
            Arc::clone(&rig.index),
            Arc::clone(&seen),
        );
        let removed = block_on(
            rig.source
                .remove_folder(&root_id(&a), move |root| async move {
                    // The two earlier steps are done by the time the config is written.
                    let rows = index.root_locations(&root).unwrap().len();
                    *record.lock().unwrap() = Some((root, rows, source.roots()));
                    Ok(())
                }),
        );
        assert_eq!(removed.unwrap(), a);
        let (saved, rows, covered) = seen.lock().unwrap().take().expect("the config was saved");
        assert_eq!(saved, a);
        assert_eq!(rows, 0, "the rows were forgotten before the save");
        assert_eq!(
            covered,
            vec![b.clone(), c.clone()],
            "the source had let A go before the save"
        );
        assert_eq!(rig.source.roots(), vec![b.clone(), c.clone()]);
        assert_eq!(
            rig.index.root_locations(&b).unwrap().len(),
            1,
            "B keeps its rows"
        );
    }

    #[test]
    fn a_folder_whose_rows_cannot_be_forgotten_stays_in_place_and_the_config_is_untouched() {
        let mut rig = Rig::new("remove-stuck");
        let (a, b, c) = (folder(USB, "A"), folder(USB, "B"), folder(USB, "C"));
        rig.file(&b, "two.flac", 2);
        rig.source.set_roots(vec![a.clone(), b.clone(), c.clone()]);
        rig.install_with(Arc::new(Quiet), POLL_INTERVAL, Arc::new(|| {}));
        // The thread has stopped, so the forget cannot reach the index.
        rig.host().shutdown();

        let saved = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saved);
        let result = block_on(rig.source.remove_folder(&root_id(&b), move |_| async move {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        }));
        assert!(result.is_err(), "{result:?}");
        assert!(!saved.load(Ordering::SeqCst), "the config is not written");
        assert_eq!(
            rig.source.roots(),
            vec![a, b.clone(), c],
            "B is back in its place"
        );
        assert_eq!(
            rig.index.root_locations(&b).unwrap().len(),
            1,
            "B's rows are untouched"
        );
        assert!(
            lock(&rig.host().control.removing).is_empty(),
            "no removal is left marked"
        );
    }

    #[test]
    fn a_config_that_cannot_be_saved_puts_the_folder_back_and_scans_it_again() {
        let mut rig = Rig::new("remove-unsaved");
        let (a, b, c) = (folder(USB, "A"), folder(USB, "B"), folder(USB, "C"));
        rig.file(&b, "two.flac", 2);
        rig.source.set_roots(vec![a.clone(), b.clone(), c.clone()]);
        let (runs_tx, runs_rx) = mpsc::channel();
        rig.install_with(
            Arc::new(Recorder {
                runs: Mutex::new(runs_tx),
            }),
            POLL_INTERVAL,
            Arc::new(|| {}),
        );

        let result = block_on(rig.source.remove_folder(&root_id(&b), |_| async {
            Err("the config is read-only".to_owned())
        }));
        assert_eq!(result.unwrap_err(), "the config is read-only");
        assert_eq!(
            rig.source.roots(),
            vec![a, b.clone(), c],
            "B is back in its place"
        );
        assert_eq!(
            runs_rx.recv_timeout(WAIT).unwrap(),
            vec![b.clone()],
            "B is scanned again, so its rows come back"
        );
        assert!(
            rig.index.root_locations(&b).unwrap().is_empty(),
            "its rows were forgotten before the save failed"
        );
    }

    #[test]
    fn a_folder_is_not_removed_while_the_library_is_not_open() {
        let source = LocalSource::new(FakeLookup::with(Vec::new()));
        source.set_roots(vec![folder(USB, "A")]);
        let saved = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saved);
        let result = block_on(source.remove_folder(
            &root_id(&folder(USB, "A")),
            move |_| async move {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            },
        ));
        assert_eq!(result.unwrap_err(), "the local library is still opening");
        assert!(!saved.load(Ordering::SeqCst));
        assert_eq!(source.roots(), vec![folder(USB, "A")]);
    }

    #[test]
    fn an_id_that_is_not_configured_changes_nothing() {
        let mut rig = Rig::new("remove-unknown");
        rig.source.set_roots(vec![folder(USB, "A")]);
        rig.install_with(Arc::new(Quiet), POLL_INTERVAL, Arc::new(|| {}));
        let saved = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saved);
        let result = block_on(
            rig.source
                .remove_folder("[\"nope\",\"x\"]", move |_| async move {
                    flag.store(true, Ordering::SeqCst);
                    Ok(())
                }),
        );
        assert_eq!(
            result.unwrap_err(),
            "no library folder has the id [\"nope\",\"x\"]"
        );
        assert!(!saved.load(Ordering::SeqCst));
        assert_eq!(rig.source.roots(), vec![folder(USB, "A")]);
    }

    #[test]
    fn a_removal_waits_its_turn_behind_another_folder_change() {
        let mut rig = Rig::new("remove-busy");
        rig.source.set_roots(vec![folder(USB, "A")]);
        rig.install_with(Arc::new(Quiet), POLL_INTERVAL, Arc::new(|| {}));
        let busy = rig.source.begin_folder_change().unwrap();
        let result = block_on(
            rig.source
                .remove_folder(&root_id(&folder(USB, "A")), |_| async { Ok(()) }),
        );
        assert_eq!(
            result.unwrap_err(),
            "another library folder change is in progress"
        );
        drop(busy);
        assert_eq!(rig.source.roots(), vec![folder(USB, "A")], "nothing moved");
    }

    #[test]
    fn requests_during_a_scan_merge_into_exactly_one_follow_up() {
        let mut rig = Rig::new("merge");
        let (a, b, c) = (folder(USB, "A"), folder(USB, "B"), folder(USB, "C"));
        rig.source.set_roots(vec![a.clone(), b.clone(), c.clone()]);
        let (scan, started, release) = gated();
        rig.start(scan.clone());

        rig.host().request(Scope::Roots(vec![key(&a)])).unwrap();
        started.recv_timeout(WAIT).expect("the first scan starts");
        rig.host().request(Scope::Roots(vec![key(&b)])).unwrap();
        rig.host().request(Scope::Roots(vec![key(&c)])).unwrap();
        rig.host().request(Scope::Roots(vec![key(&b)])).unwrap();
        release.send(()).unwrap();
        started
            .recv_timeout(WAIT)
            .expect("the one follow-up starts");
        release.send(()).unwrap();
        rig.host().shutdown();

        let runs = scan.runs.lock().unwrap().clone();
        assert_eq!(runs.len(), 2, "three requests make exactly one follow-up");
        assert_eq!(runs[0], vec![a]);
        assert_eq!(runs[1], vec![b, c], "the follow-up covers every request");
    }

    #[test]
    fn a_full_rescan_request_absorbs_the_others() {
        let mut rig = Rig::new("absorb");
        let (a, b) = (folder(USB, "A"), folder(USB, "B"));
        rig.source.set_roots(vec![a.clone(), b.clone()]);
        let (scan, started, release) = gated();
        rig.start(scan.clone());
        rig.host().request(Scope::Roots(vec![key(&a)])).unwrap();
        started.recv_timeout(WAIT).unwrap();
        rig.host().request(Scope::Roots(vec![key(&a)])).unwrap();
        rig.host().request(Scope::All).unwrap();
        release.send(()).unwrap();
        started.recv_timeout(WAIT).unwrap();
        release.send(()).unwrap();
        rig.host().shutdown();
        let runs = scan.runs.lock().unwrap().clone();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1], vec![a, b]);
    }

    #[test]
    fn removing_a_root_cancels_the_scan_that_covers_it_and_forgets_its_locations() {
        let mut rig = Rig::new("removal");
        let (a, b) = (folder(USB, "A"), folder(USB, "B"));
        rig.file(&a, "one.flac", 1);
        rig.file(&a, "two.flac", 2);
        rig.file(&b, "three.flac", 3);
        rig.source.set_roots(vec![a.clone(), b.clone()]);
        let (scan, started, release) = gated();
        rig.start(scan.clone());
        rig.host().request(Scope::All).unwrap();
        started
            .recv_timeout(WAIT)
            .expect("the scan covering both folders starts");

        // The config drops A first, then the host is asked to forget it.
        rig.source.set_roots(vec![b.clone()]);
        let report = block_on(rig.host().forget_root(a.clone())).unwrap();
        assert_eq!(report.locations, 2, "A's two files leave the index");
        assert_eq!(report.tracks, 2);
        assert!(rig.index.root_locations(&a).unwrap().is_empty());
        assert_eq!(
            rig.index.root_locations(&b).unwrap().len(),
            1,
            "B is untouched"
        );

        started
            .recv_timeout(WAIT)
            .expect("the cancelled scan runs again for what remains");
        release.send(()).unwrap();
        rig.host().shutdown();
        let runs = scan.runs.lock().unwrap().clone();
        assert_eq!(runs[0], vec![a, b.clone()]);
        assert_eq!(
            runs[1],
            vec![b],
            "the follow-up reads the roots as they are now"
        );
    }

    #[test]
    fn forgetting_missing_tracks_runs_on_the_host_and_reports_what_it_removed() {
        let mut rig = Rig::new("missing");
        let a = folder(USB, "A");
        rig.file(&a, "one.flac", 1);
        rig.index.set_root_available(&a, false).unwrap();
        rig.source.set_roots(vec![a.clone()]);
        let (scan, _started, _release) = gated();
        rig.start(scan);
        let report = block_on(rig.host().forget_missing()).unwrap();
        assert_eq!(report.locations, 1);
        assert_eq!(report.tracks, 1);
        assert!(rig.index.root_locations(&a).unwrap().is_empty());
        rig.host().shutdown();
    }

    #[test]
    fn an_exclusive_job_runs_on_the_scan_thread_and_answers_once() {
        let mut rig = Rig::new("exclusive");
        rig.start(Arc::new(Quiet));
        let thread = block_on(
            rig.host()
                .exclusive(|_index| std::thread::current().name().map(str::to_owned)),
        )
        .expect("the job ran");
        assert_eq!(thread.as_deref(), Some("oxitide-local-scan"));
    }

    #[test]
    fn shutdown_returns_within_its_bound_even_when_a_scan_ignores_cancellation() {
        let mut rig = Rig::new("stuck");
        rig.source.set_roots(vec![folder(USB, "A")]);
        let (started_tx, started_rx) = mpsc::channel();
        let (never_tx, never_rx) = mpsc::channel::<()>();
        rig.start(Arc::new(StuckScan {
            started: Mutex::new(started_tx),
            never: Mutex::new(never_rx),
        }));
        rig.host().request(Scope::All).unwrap();
        started_rx.recv_timeout(WAIT).unwrap();

        // The bound is a constant, so no clock is read: the wait gives up on a
        // thread that does not end, and reports that it did not.
        assert!(SHUTDOWN_WAIT <= Duration::from_secs(1));
        assert!(
            !rig.host().shutdown_within(Duration::from_millis(20)),
            "a thread stuck in a read is not joined"
        );
        // Releasing the read lets the thread end, so the test leaves nothing running.
        drop(never_tx);
        rig.host().wait_exit();
    }

    #[test]
    fn shutdown_cancels_a_running_scan_and_nothing_follows_it() {
        let mut rig = Rig::new("cancel");
        rig.source.set_roots(vec![folder(USB, "A")]);
        let (scan, started, _release) = gated();
        rig.start(scan.clone());
        rig.host().request(Scope::All).unwrap();
        started.recv_timeout(WAIT).unwrap();
        rig.host().shutdown();
        rig.host().wait_exit();
        assert_eq!(
            scan.runs.lock().unwrap().len(),
            1,
            "the scan was cancelled and nothing followed it"
        );
    }

    #[test]
    fn the_volume_poll_marks_an_absent_root_unavailable_and_scans_a_returning_one_once() {
        let rig = Rig::new("poll");
        let music = folder(USB, "Music");
        rig.file(&music, "one.flac", 1);
        rig.source.set_roots(vec![music.clone()]);
        let mut presence = HashMap::new();

        let baseline = poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(
            !baseline.changed && baseline.returned.is_empty(),
            "the first look is the baseline"
        );

        rig.lookup.detach(USB);
        let gone = poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(gone.changed);
        assert!(gone.returned.is_empty());
        assert!(!rig.index.root_locations(&music).unwrap()[0].available);
        let still_gone = poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(!still_gone.changed, "an absence is announced once");

        rig.lookup.attach(drive(USB, "F:/", VolumeKind::Removable));
        let back = poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(back.changed);
        assert_eq!(
            back.returned,
            vec![key(&music)],
            "the returning root is scanned"
        );
        let steady = poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(steady.returned.is_empty(), "and only once");
    }

    #[test]
    fn a_poll_forgets_the_presence_of_a_root_that_is_no_longer_configured() {
        let rig = Rig::new("forget-presence");
        let a = folder(USB, "A");
        rig.source.set_roots(vec![a.clone()]);
        let mut presence = HashMap::new();
        poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert_eq!(presence.len(), 1);
        rig.source.set_roots(Vec::new());
        poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(presence.is_empty());
    }

    #[test]
    fn a_folder_on_the_other_drive_is_not_touched_by_the_poll_of_this_one() {
        let rig = Rig::new("other-drive");
        let music = folder(USB, "Music");
        rig.file(&folder(DISK, "Music"), "two.flac", 2);
        rig.source
            .set_roots(vec![music.clone(), folder(DISK, "Music")]);
        let mut presence = HashMap::new();
        poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        rig.lookup.detach(USB);
        poll_volumes(&rig.source, &rig.index, rig.lookup.as_ref(), &mut presence);
        assert!(rig.index.root_locations(&folder(DISK, "Music")).unwrap()[0].available);
    }
}
