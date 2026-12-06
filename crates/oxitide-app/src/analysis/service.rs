//! The analysis service: the job thread, the helper thread and what they share (see the
//! module doc of `analysis`).

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use oxitide_audio::analysis::{analyze_file, AnalysisError, FileAnalysisError, TrackAnalysis};
use oxitide_core::TrackRef;
use oxitide_local::analysis::{self as stored, Candidate, Failure, FailureReason, Pick};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::index::{Index, LocationKey};
use oxitide_local::volume::{VolumeId, VolumeLookup};

use super::cache::{MeasureCache, VERSION};
use super::rules::{
    decide, interrupts, tracks_at_once, Decision, Inputs, PauseReason, PerfMode, PlayingDrive,
};
use super::watch::Seen;
use super::AnalysisStatus;

/// What the service reads from the app at one moment. Tests substitute their own.
#[derive(Debug, Clone, Default)]
pub struct HostInputs {
    /// *Analyse library*.
    pub enabled: bool,
    /// *Pause analysis while playing*.
    pub pause_while_playing: bool,
    pub perf: Option<PerfMode>,
    /// Local is on and its index is open.
    pub local_ready: bool,
    /// The scan host reports a scan or the indexing after it.
    pub scan_running: bool,
    /// The OS says the computer runs on battery (unknown is `false`).
    pub on_battery: bool,
    /// AutoMix is on.
    pub automix: bool,
    /// The drives the user marked to be read beside playback (`[local]
    /// read_beside_playback`), read with the other settings. Usually empty.
    pub marked_drives: Vec<VolumeId>,
    /// *Tracks analysed at once* (`LocalConfig::tracks_at_once`); 0 reads as 1.
    pub tracks_at_once: usize,
    /// What the engine's events said.
    pub seen: Seen,
}

/// What the service needs from the app.
pub trait AnalysisHost: Send + Sync + 'static {
    /// The open index, upgraded for one read or write; `None` while Local has none.
    fn index(&self) -> Option<Arc<Index>>;
    fn lookup(&self) -> Arc<dyn VolumeLookup + Send + Sync>;
    /// The inputs now. Called by both threads, about once a second and around each
    /// track: memory reads and at most a cheap OS query.
    fn inputs(&self, now: Instant) -> HostInputs;
    /// The status changed (at most once per [`Timing::emit_gap`], never while the window
    /// is hidden).
    fn changed(&self, status: &AnalysisStatus);
    /// The volumes of library folders last seen away. Memory only.
    fn away_volumes(&self) -> Vec<VolumeId>;
    /// Whether the main window is hidden to the tray (minimised is not).
    fn window_hidden(&self) -> bool;
}

/// The service's clock.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// The longest a waiting thread sleeps before it looks again.
    pub tick: Duration,
    /// The shortest gap between two status events.
    pub emit_gap: Duration,
    /// With nothing left to analyse, how long the job sleeps before it looks again (a
    /// scan, a store or a playback change wakes it sooner).
    pub idle: Duration,
    /// How long a drive that was away, or a file that could not be read this time, is
    /// left out before it is tried again.
    pub defer: Duration,
    /// Whether the job thread drops to background priority. The app does; tests keep
    /// normal priority so the OS scheduler is not part of their timing.
    pub lower_priority: bool,
    /// The processor's cores for `rules::tracks_at_once`; `None` asks the OS once, at the
    /// start. Tests set it, so how many tracks run at once does not depend on the machine.
    pub cores: Option<usize>,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            tick: Duration::from_secs(1),
            emit_gap: Duration::from_secs(1),
            idle: Duration::from_secs(30),
            defer: Duration::from_secs(600),
            lower_priority: true,
            cores: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Job,
    Helper,
}

#[derive(Default)]
struct State {
    stopping: bool,
    /// No database access (Local is being removed); [`AnalysisService::resume`] ends it.
    paused: bool,
    /// Which thread holds an `Arc<Index>` right now.
    job_db: bool,
    helper_db: bool,
    /// Threads that have returned.
    exited: u8,
    /// The volumes of the files being analysed (one per file in flight).
    analysing: Vec<VolumeId>,
    status: AnalysisStatus,
    status_dirty: bool,
    last_emit: Option<Instant>,
    counts_dirty: bool,
    /// A playback or config change the job has not looked at yet.
    nudged: bool,
    scan_seen: Option<Instant>,
    scan_was_running: bool,
    /// The playing track and its drive, once looked up.
    playing_drive: Option<(TrackRef, Option<PlayingDrive>)>,
    /// The cache generation last loaded.
    loaded: Option<u64>,
    away: Vec<(VolumeId, Instant)>,
    deferred: Vec<(String, Instant)>,
    /// Every track is analysed or failed: the job sleeps until the index changes.
    exhausted: bool,
    /// The most files the job has had in flight at once.
    #[cfg(test)]
    widest: usize,
}

struct Shared {
    host: Arc<dyn AnalysisHost>,
    cache: Arc<MeasureCache>,
    timing: Timing,
    state: Mutex<State>,
    job_wake: Condvar,
    helper_wake: Condvar,
    /// The analyses in flight stop at their next decoded buffer.
    cancel: AtomicBool,
    /// The processor's cores, as the OS reported them at the start
    /// (`rules::tracks_at_once` leaves one free).
    cores: usize,
}

/// What a thread reads before it decides: the rule's inputs, the window of upcoming local
/// tracks, and *Tracks analysed at once*.
struct Look {
    inputs: Inputs,
    window: Arc<Vec<String>>,
    tracks_at_once: usize,
}

impl Look {
    /// How many tracks may be in flight now.
    fn width(&self, cores: usize) -> usize {
        tracks_at_once(self.inputs.playing, self.tracks_at_once, cores)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The service. Dropping it stops both threads (see [`AnalysisService::stop`]).
pub struct AnalysisService {
    shared: Arc<Shared>,
}

impl AnalysisService {
    pub fn start(
        host: Arc<dyn AnalysisHost>,
        cache: Arc<MeasureCache>,
        timing: Timing,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            host,
            cache,
            timing,
            state: Mutex::new(State {
                counts_dirty: true,
                status: AnalysisStatus {
                    paused_reason: Some(PauseReason::Unavailable),
                    ..AnalysisStatus::default()
                },
                ..State::default()
            }),
            job_wake: Condvar::new(),
            helper_wake: Condvar::new(),
            cancel: AtomicBool::new(false),
            cores: timing
                .cores
                .unwrap_or_else(|| thread::available_parallelism().map_or(1, usize::from)),
        });
        let job = Arc::clone(&shared);
        thread::Builder::new()
            .name("oxitide-analysis".to_owned())
            .spawn(move || {
                if job.timing.lower_priority {
                    crate::background::lower_priority("analysis");
                }
                run_job(&job);
                job.exit();
            })?;
        let helper = Arc::clone(&shared);
        let started = thread::Builder::new()
            .name("oxitide-analysis-helper".to_owned())
            .spawn(move || {
                run_helper(&helper);
                helper.exit();
            });
        if let Err(error) = started {
            shared.stop_flag();
            return Err(error);
        }
        Ok(Self { shared })
    }

    /// The status as it stands. Memory only.
    pub fn status(&self) -> AnalysisStatus {
        lock(&self.shared.state).status.clone()
    }

    /// Playback, a setting or the power changed: both threads look again now (the helper
    /// abandons the file in flight if what changed requires it, `rules::interrupts`).
    /// Cheap: one short lock and two notifications, so an engine listener may call it.
    pub fn wake(&self) {
        lock(&self.shared.state).nudged = true;
        self.shared.job_wake.notify_all();
        self.shared.helper_wake.notify_all();
    }

    /// A drive left or came back: the away count is read again, and a drive the job found
    /// away is looked for afresh. One short lock.
    pub fn drives_changed(&self) {
        {
            let mut state = lock(&self.shared.state);
            state.counts_dirty = true;
            state.away.clear();
        }
        self.wake();
    }

    /// The main window was hidden or shown: a status held while it was hidden goes out.
    pub fn window_changed(&self) {
        self.shared.helper_wake.notify_all();
    }

    /// The index changed (a scan ended, a tag job, a folder removed): the counts are read
    /// again and the job looks for new tracks.
    pub fn note_index(&self) {
        {
            let mut state = lock(&self.shared.state);
            state.counts_dirty = true;
            state.exhausted = false;
        }
        self.wake();
    }

    /// Stops database access and the analysis in flight, then waits up to `wait` for each
    /// thread to let go of the index, so removing Local can delete `local.db`. Returns
    /// whether neither holds it; access stays stopped until [`AnalysisService::resume`].
    pub fn pause(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        state.paused = true;
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.shared.job_wake.notify_all();
        self.shared.helper_wake.notify_all();
        while state.job_db || state.helper_db {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .shared
                .helper_wake
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }

    /// Lets the threads use the index again after a [`AnalysisService::pause`] whose
    /// removal did not happen.
    pub fn resume(&self) {
        {
            let mut state = lock(&self.shared.state);
            state.paused = false;
            state.exhausted = false;
        }
        self.wake();
    }

    /// Local's data was removed: the cache answers nothing and the counts are zero.
    pub fn clear(&self) {
        self.shared.cache.clear();
        let mut state = lock(&self.shared.state);
        state.status = AnalysisStatus {
            paused_reason: Some(PauseReason::Unavailable),
            ..AnalysisStatus::default()
        };
        state.status_dirty = true;
        state.loaded = None;
        state.exhausted = false;
        drop(state);
        self.shared.helper_wake.notify_all();
    }

    /// Stops both threads: the analysis in flight ends at its next decoded buffer. Waits up
    /// to `wait` and reports whether both ended; a thread stuck in a disk read is left to
    /// the process exit.
    pub fn stop(&self, wait: Duration) -> bool {
        self.shared.stop_flag();
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        while state.exited < 2 {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .shared
                .helper_wake
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }
}

impl Drop for AnalysisService {
    fn drop(&mut self) {
        self.shared.stop_flag();
    }
}

impl Shared {
    fn stop_flag(&self) {
        lock(&self.state).stopping = true;
        self.cancel.store(true, Ordering::SeqCst);
        self.job_wake.notify_all();
        self.helper_wake.notify_all();
    }

    fn exit(&self) {
        lock(&self.state).exited += 1;
        self.helper_wake.notify_all();
    }

    fn stopping(&self) -> bool {
        lock(&self.state).stopping
    }

    /// Runs `work` on the index with `role`'s hold recorded, so a pause can wait for it.
    /// `None` when paused, stopping or Local has no index.
    fn with_index<R>(&self, role: Role, work: impl FnOnce(&Index) -> R) -> Option<R> {
        {
            let mut state = lock(&self.state);
            if state.paused || state.stopping {
                return None;
            }
            match role {
                Role::Job => state.job_db = true,
                Role::Helper => state.helper_db = true,
            }
        }
        let result = self.host.index().map(|index| {
            let result = work(&index);
            drop(index);
            result
        });
        {
            let mut state = lock(&self.state);
            match role {
                Role::Job => state.job_db = false,
                Role::Helper => state.helper_db = false,
            }
        }
        self.helper_wake.notify_all();
        result
    }

    /// The rule's inputs now, the window of upcoming local tracks and the setting.
    fn look(&self, now: Instant, role: Role) -> Look {
        let host = self.host.inputs(now);
        let current = host
            .seen
            .current
            .clone()
            .filter(|track| track.is_source(LOCAL_SOURCE_KEY));
        let (since_scan, known_drive) = {
            let mut state = lock(&self.state);
            if host.scan_running {
                state.scan_seen = Some(now);
            } else if state.scan_was_running {
                // A scan ended: what is in the index, and so the counts, may have moved.
                state.counts_dirty = true;
            }
            state.scan_was_running = host.scan_running;
            let known = match (&current, &state.playing_drive) {
                (Some(track), Some((seen, drive))) if seen == track => Some(drive.clone()),
                _ => None,
            };
            (
                state
                    .scan_seen
                    .map(|seen| now.saturating_duration_since(seen)),
                known,
            )
        };
        let mut playing_drive = match (&current, known_drive) {
            (None, _) => None,
            (Some(_), Some(drive)) => drive,
            (Some(track), None) => self.look_up_drive(track, role, &host.marked_drives),
        };
        // The mark is read on every decision, not with the once-per-track class: a change
        // counts from the next pick (and the helper's next look at the file in flight).
        if let Some(drive) = playing_drive.as_mut() {
            drive.marked = host.marked_drives.contains(&drive.volume);
        }
        let inputs = Inputs {
            enabled: host.enabled,
            pause_while_playing: host.pause_while_playing,
            perf: host.perf.unwrap_or(PerfMode::None),
            local_ready: host.local_ready,
            scan_running: host.scan_running,
            since_scan,
            on_battery: host.on_battery,
            playing: host.seen.playing,
            since_start: host.seen.since_start,
            automix: host.automix,
            remaining_ms: host.seen.remaining_ms,
            playing_drive,
        };
        Look {
            inputs,
            window: host.seen.window,
            tracks_at_once: host.tracks_at_once,
        }
    }

    /// The drive of `track`'s file and its class, asked once per playing track. The OS
    /// query runs on the calling analysis thread with no lock held. An index that cannot
    /// be asked now is not remembered.
    fn look_up_drive(
        &self,
        track: &TrackRef,
        role: Role,
        marked_drives: &[VolumeId],
    ) -> Option<PlayingDrive> {
        let volume = self.with_index(role, |index| {
            stored::primary_volume(index, track.id()).ok().flatten()
        })?;
        let drive = volume.map(|volume| PlayingDrive {
            class: self.host.lookup().drive_class(&volume),
            marked: marked_drives.contains(&volume),
            volume,
        });
        // S16 says which kind of drive it played from (T49) and whether the user marked it
        // (T51); nothing outside a perf run.
        crate::perf::playing_drive(
            track,
            drive.as_ref().map(|drive| (drive.class, drive.marked)),
        );
        lock(&self.state).playing_drive = Some((track.clone(), drive.clone()));
        drive
    }

    /// Records the status; the helper sends it.
    fn set_status(&self, running: bool, reason: Option<PauseReason>) {
        let mut state = lock(&self.state);
        if state.status.running != running || state.status.paused_reason != reason {
            state.status.running = running;
            state.status.paused_reason = reason;
            state.status_dirty = true;
            drop(state);
            self.helper_wake.notify_all();
        }
    }

    /// The job sleeps up to `timeout`, or until a nudge or a stop.
    fn job_wait(&self, timeout: Duration) {
        let mut state = lock(&self.state);
        if state.nudged || state.stopping {
            state.nudged = false;
            return;
        }
        let (mut state, _) = self
            .job_wake
            .wait_timeout(state, timeout)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.nudged = false;
    }

    /// What the next pick leaves out: the playing file's drive, the drives found away and
    /// the tracks deferred, the expired ones dropped first.
    fn skips(&self, now: Instant, playing: Option<VolumeId>) -> (Vec<VolumeId>, Vec<String>) {
        let defer = self.timing.defer;
        let mut state = lock(&self.state);
        state
            .away
            .retain(|(_, at)| now.saturating_duration_since(*at) < defer);
        state
            .deferred
            .retain(|(_, at)| now.saturating_duration_since(*at) < defer);
        let mut volumes: Vec<VolumeId> = state.away.iter().map(|(v, _)| v.clone()).collect();
        if let Some(volume) = playing {
            if !volumes.contains(&volume) {
                volumes.push(volume);
            }
        }
        let tracks = state.deferred.iter().map(|(t, _)| t.clone()).collect();
        (volumes, tracks)
    }

    /// The pick found nothing: say why. Something left on the playing file's drive is
    /// `Drive`; nothing left at all (no drive or track skipped would change that) marks the
    /// library done until the index changes; what only waits on a drive that is away, or a
    /// deferred track, is not a state the line names.
    fn nothing_picked(&self, pick: &Pick<'_>, playing: Option<&VolumeId>) {
        let found = |pick: &Pick<'_>| {
            self.with_index(Role::Job, |index| stored::candidates(index, pick))
                .and_then(Result::ok)
                .map(|found| !found.is_empty())
        };
        if let Some(playing) = playing {
            let others: Vec<VolumeId> = pick
                .skip_volumes
                .iter()
                .filter(|volume| *volume != playing)
                .cloned()
                .collect();
            if found(&Pick {
                skip_volumes: &others,
                ..*pick
            }) == Some(true)
            {
                self.set_status(false, Some(PauseReason::Drive));
                return;
            }
        }
        let everything = Pick {
            skip_volumes: &[],
            skip_tracks: &[],
            ..*pick
        };
        if found(&everything) == Some(false) {
            lock(&self.state).exhausted = true;
        }
        self.set_status(false, None);
    }

    fn mark_away(&self, volume: VolumeId, now: Instant) {
        let mut state = lock(&self.state);
        if !state.away.iter().any(|(known, _)| *known == volume) {
            state.away.push((volume, now));
        }
    }

    fn defer(&self, track: String, now: Instant) {
        let mut state = lock(&self.state);
        if !state.deferred.iter().any(|(known, _)| *known == track) {
            state.deferred.push((track, now));
        }
    }
}

/// The job: decide, pick a track (several while nothing plays, *Tracks analysed at once*),
/// analyse them, store the results, again.
fn run_job(shared: &Shared) {
    loop {
        if shared.stopping() {
            return;
        }
        if lock(&shared.state).paused {
            shared.set_status(false, Some(PauseReason::Unavailable));
            shared.job_wait(shared.timing.tick);
            continue;
        }
        let now = Instant::now();
        let look = shared.look(now, Role::Job);
        let width = look.width(shared.cores);
        let decision = decide(&look.inputs);
        if lock(&shared.state).exhausted {
            // Everything is analysed: playback, battery or a scan change nothing until the
            // index does (`note_index`), so the status stays "done" and no event goes out per
            // track. Only the job being off or Local gone is still said.
            let reason = match decision {
                Decision::Wait(
                    reason @ (PauseReason::Off | PauseReason::Perf | PauseReason::Unavailable),
                ) => Some(reason),
                _ => None,
            };
            shared.set_status(false, reason);
            shared.job_wait(shared.timing.idle);
            continue;
        }
        let skip = match decision {
            Decision::Wait(reason) => {
                shared.set_status(false, Some(reason));
                shared.job_wait(shared.timing.tick);
                continue;
            }
            Decision::Run { skip } => skip,
        };
        let (skip_volumes, skip_tracks) = shared.skips(now, skip.clone());
        let pick = Pick {
            version: VERSION,
            first: &look.window,
            skip_volumes: &skip_volumes,
            skip_tracks: &skip_tracks,
            limit: width,
        };
        let candidates =
            match shared.with_index(Role::Job, |index| stored::candidates(index, &pick)) {
                None => {
                    shared.set_status(false, Some(PauseReason::Unavailable));
                    shared.job_wait(shared.timing.tick);
                    continue;
                }
                Some(Err(error)) => {
                    // An index error names no tag value or path.
                    tracing::warn!("the analysis job cannot read the local library: {error}");
                    shared.set_status(false, None);
                    shared.job_wait(shared.timing.idle);
                    continue;
                }
                Some(Ok(found)) if !found.is_empty() => found,
                Some(Ok(_)) => {
                    shared.nothing_picked(&pick, skip.as_ref());
                    shared.job_wait(shared.timing.idle);
                    continue;
                }
            };
        analyse_all(shared, candidates, now);
    }
}

/// What one file's analysis came to: the analyser's answer, or its panic.
type Outcome = thread::Result<Result<TrackAnalysis, FileAnalysisError>>;

/// Analyses the candidates, one on this thread and each other on a worker thread of its
/// own, all at once, and records what came of each here, in pick order. The workers do
/// the decode and the analysis only: every index read and write stays on the job thread.
fn analyse_all(shared: &Shared, candidates: Vec<Candidate>, now: Instant) {
    let lookup = shared.host.lookup();
    let mut ready = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        match candidate.path(lookup.as_ref()) {
            Some(path) => ready.push((candidate, path)),
            None => {
                // The drive is away (the index has not noticed yet), or the path is not a
                // plain one.
                shared.mark_away(candidate.root.volume.clone(), now);
                shared.defer(candidate.track, now);
            }
        }
    }
    if ready.is_empty() {
        return;
    }
    {
        let mut state = lock(&shared.state);
        if state.stopping || state.paused {
            return;
        }
        state.analysing = ready
            .iter()
            .map(|(candidate, _)| candidate.root.volume.clone())
            .collect();
        #[cfg(test)]
        {
            state.widest = state.widest.max(ready.len());
        }
        shared.cancel.store(false, Ordering::SeqCst);
    }
    shared.set_status(true, None);
    // The helper checks the files against what plays from here on (`rules::interrupts`).
    shared.helper_wake.notify_all();
    let outcomes = run_analyses(shared, &ready);
    lock(&shared.state).analysing.clear();
    for ((candidate, path), outcome) in ready.into_iter().zip(outcomes) {
        record(shared, candidate, &path, lookup.as_ref(), outcome, now);
    }
}

/// One file's analysis, its panic caught.
fn analyse_path(path: &Path, cancel: &AtomicBool) -> Outcome {
    catch_unwind(AssertUnwindSafe(|| analyze_file(path, cancel)))
}

/// Runs the analyses at once: the first on this thread, the others on scoped worker
/// threads at the job's priority. A worker that cannot be started runs here after the
/// first. The outcomes come back in the order of `ready`.
fn run_analyses(shared: &Shared, ready: &[(Candidate, PathBuf)]) -> Vec<Outcome> {
    let Some(((_, first), rest)) = ready.split_first() else {
        return Vec::new();
    };
    if rest.is_empty() {
        return vec![analyse_path(first, &shared.cancel)];
    }
    thread::scope(|scope| {
        let workers: Vec<_> = rest
            .iter()
            .map(|(_, path)| {
                let started = thread::Builder::new()
                    .name("oxitide-analysis-worker".to_owned())
                    .spawn_scoped(scope, move || {
                        if shared.timing.lower_priority {
                            crate::background::lower_priority("analysis worker");
                        }
                        analyse_path(path, &shared.cancel)
                    });
                (path, started)
            })
            .collect();
        let mut outcomes = Vec::with_capacity(ready.len());
        outcomes.push(analyse_path(first, &shared.cancel));
        for (path, started) in workers {
            outcomes.push(match started {
                Ok(worker) => worker.join().and_then(|outcome| outcome),
                Err(error) => {
                    tracing::warn!("an analysis worker could not start: {error}");
                    analyse_path(path, &shared.cancel)
                }
            });
        }
        outcomes
    })
}

/// Records what one file's analysis came to: the analysis stored, a failure recorded, or
/// the track left for later.
fn record(
    shared: &Shared,
    candidate: Candidate,
    path: &Path,
    lookup: &dyn VolumeLookup,
    result: Outcome,
    now: Instant,
) {
    let reason = match result {
        Ok(Ok(analysis)) => {
            let json = analysis.to_json();
            match shared.with_index(Role::Job, |index| {
                index.store_analysis(&candidate.track, VERSION, json)
            }) {
                Some(Ok(_)) => {
                    lock(&shared.state).counts_dirty = true;
                    // A track the engine may ask for soon is loaded at once.
                    shared.cache.stored(&candidate.track);
                    shared.helper_wake.notify_all();
                }
                Some(Err(error)) => {
                    tracing::warn!("an analysis could not be stored: {error}");
                    shared.defer(candidate.track, now);
                }
                // Paused or stopping: the result is dropped and the track is analysed again.
                None => {}
            }
            return;
        }
        Ok(Err(FileAnalysisError::Analysis(AnalysisError::Cancelled))) => return,
        Ok(Err(FileAnalysisError::Analysis(AnalysisError::TooShort))) => FailureReason::TooShort,
        Ok(Err(FileAnalysisError::Analysis(AnalysisError::BadFormat))) => FailureReason::BadFormat,
        Ok(Err(FileAnalysisError::File(_))) => match file_now(path, &candidate, lookup) {
            FileNow::There => FailureReason::File,
            FileNow::Gone => {
                // Gone from a drive that is there: the index is told, as playback tells it
                // (V2-D35), so the track counts as missing and is not picked again until a
                // rescan finds the file (or removes it) or *Forget missing* does. Not
                // deferred as well: a rescan that finds it brings it back at once. Only a
                // mark that could not be written defers it, so it is not tried in a loop.
                if !mark_vanished(shared, &candidate) {
                    shared.defer(candidate.track, now);
                }
                return;
            }
            // Its drive went, or the OS would not say: not the file's fault. Later.
            FileNow::Unknown => {
                shared.defer(candidate.track, now);
                return;
            }
        },
        Err(_) => {
            tracing::warn!("the analysis of a local track panicked; it is tried again later");
            shared.defer(candidate.track, now);
            return;
        }
    };
    let failure = Failure {
        track: candidate.track.clone(),
        version: VERSION,
        reason,
        size: candidate.size,
        mtime: candidate.mtime,
    };
    match shared.with_index(Role::Job, |index| index.record_analysis_failure(failure)) {
        Some(Ok(_)) => lock(&shared.state).counts_dirty = true,
        Some(Err(error)) => {
            tracing::warn!("an analysis failure could not be recorded: {error}");
            shared.defer(candidate.track, now);
        }
        None => {}
    }
    shared.helper_wake.notify_all();
}

/// What a file that failed to open or decode is, looked at again after the failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileNow {
    /// Still there, at the same path on a connected drive: the failure is the file's.
    There,
    /// Its drive is connected (at the same place) and nothing is at its path, or a folder
    /// is.
    Gone,
    /// Its drive went or moved, or the OS would not say.
    Unknown,
}

/// Looks at a failed file again: the root is resolved afresh (a drive pulled out mid-read
/// does not resolve; one back under another mount point gives another path), and only a
/// file the OS says is not there is gone, as playback decides (`catalog::resolve`).
fn file_now(path: &Path, candidate: &Candidate, lookup: &dyn VolumeLookup) -> FileNow {
    match candidate.path(lookup) {
        Some(fresh) if fresh == path => {}
        _ => return FileNow::Unknown,
    }
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => FileNow::There,
        Ok(_) => FileNow::Gone,
        Err(error) if error.kind() == io::ErrorKind::NotFound => FileNow::Gone,
        Err(_) => FileNow::Unknown,
    }
}

/// Marks the candidate's location unavailable, one write, and says whether it was. Best
/// effort, as playback's: the next scan of its root sets the flag right either way.
fn mark_vanished(shared: &Shared, candidate: &Candidate) -> bool {
    let key = LocationKey {
        root: candidate.root.clone(),
        relative_path: candidate.relative_path.clone(),
    };
    let marked = matches!(
        shared.with_index(Role::Job, |index| index.set_location_available(&key, false)),
        Some(Ok(true))
    );
    if marked {
        lock(&shared.state).counts_dirty = true;
        shared.helper_wake.notify_all();
    }
    marked
}

/// The helper: the cache loads, the watchdog over the file in flight, the counts, and the
/// throttled status event.
fn run_helper(shared: &Shared) {
    loop {
        let analysing = {
            let state = lock(&shared.state);
            if state.stopping {
                return;
            }
            if state.paused {
                drop(
                    shared
                        .helper_wake
                        .wait_timeout(state, shared.timing.tick)
                        .unwrap_or_else(|poisoned| poisoned.into_inner()),
                );
                continue;
            }
            state.analysing.clone()
        };
        let now = Instant::now();

        // The engine's cache: the window's stored measures, loaded off the playback worker.
        let (generation, ids) = shared.cache.wanted();
        if lock(&shared.state).loaded != Some(generation) {
            match shared.with_index(Role::Helper, |index| stored::stored(index, VERSION, &ids)) {
                Some(Ok(rows)) => {
                    shared.cache.load(&rows);
                    lock(&shared.state).loaded = Some(generation);
                }
                Some(Err(error)) => {
                    tracing::warn!("stored analyses could not be read: {error}");
                    lock(&shared.state).loaded = Some(generation);
                }
                // No index yet: tried again on the next tick.
                None => {}
            }
        }

        // The files in flight stop when what plays now clashes with one of them, or when
        // more are in flight than may be now (playback started, or the setting went
        // down): the job then picks again, as many as it may. Abandoned files are not
        // failures; they are analysed again from their start.
        if !analysing.is_empty() {
            let look = shared.look(now, Role::Helper);
            let decision = decide(&look.inputs);
            if analysing.len() > look.width(shared.cores)
                || analysing.iter().any(|volume| interrupts(&decision, volume))
            {
                shared.cancel.store(true, Ordering::SeqCst);
            }
        }

        // The status, at most once per gap; the counts are read for it.
        let due = {
            let state = lock(&shared.state);
            let dirty = state.status_dirty || state.counts_dirty;
            match state.last_emit {
                _ if !dirty => None,
                None => Some(now),
                Some(last) => Some(last + shared.timing.emit_gap),
            }
        };
        let mut next = now + shared.timing.tick;
        if let Some(due) = due {
            if due <= now {
                emit(shared);
            } else {
                next = next.min(due);
            }
        }

        let state = lock(&shared.state);
        if state.stopping {
            return;
        }
        drop(
            shared
                .helper_wake
                .wait_timeout(state, next.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
    }
}

/// The tracks that wait for a drive in `away`: due, and their file is on it. No query
/// while every drive is there.
fn away_count(index: &Index, away: &[VolumeId]) -> Result<u64, oxitide_local::index::Error> {
    if away.is_empty() {
        return Ok(0);
    }
    Ok(stored::due_by_volume(index, VERSION)?
        .iter()
        .filter(|(volume, _)| away.contains(volume))
        .map(|(_, count)| count)
        .sum())
}

/// Reads the counts if they moved, and sends the status if it changed and the window can
/// show it: while the window is hidden the change is kept, and the latest status goes
/// out once it shows. The gap counts from the moment the event goes out, after the counts
/// read, so a slow read cannot bunch two events together.
fn emit(shared: &Shared) {
    // Taken before the read: a change that arrives during it is read again.
    let read = std::mem::take(&mut lock(&shared.state).counts_dirty);
    if read {
        let away = shared.host.away_volumes();
        let found = shared.with_index(Role::Helper, |index| {
            Ok::<_, oxitide_local::index::Error>((
                stored::counts(index, VERSION)?,
                away_count(index, &away)?,
                stored::missing(index, VERSION, &away)?,
            ))
        });
        let mut state = lock(&shared.state);
        match found {
            Some(Ok((counts, away, missing))) => {
                let status = &mut state.status;
                let changed = status.analysed != counts.analysed
                    || status.failed != counts.failed
                    || status.total != counts.total
                    || status.away != away
                    || status.missing != missing;
                status.analysed = counts.analysed;
                status.failed = counts.failed;
                status.total = counts.total;
                status.away = away;
                status.missing = missing;
                state.status_dirty |= changed;
            }
            // No index, or it cannot be read: asked again on a later tick.
            _ => state.counts_dirty = true,
        }
    }
    if shared.host.window_hidden() {
        return;
    }
    let status = {
        let mut state = lock(&shared.state);
        if !state.status_dirty {
            return;
        }
        state.status_dirty = false;
        state.last_emit = Some(Instant::now());
        state.status.clone()
    };
    shared.host.changed(&status);
}

#[cfg(test)]
mod tests;
