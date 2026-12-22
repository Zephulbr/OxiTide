//! The mix service: cached rows and shelves, and the debounced recompute (see the module
//! doc of `mixes`). The pattern is tag health's (`sources::tag_health`): one plain thread,
//! the pure [`Debounce`] over injected instants, `pause`/`resume`/`clear` for removing
//! Local.

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use oxitide_local::mixes::MixTrack;

use super::features::MixFeatures;
use super::rules::{self, OtherPlay, Play, Shelf};
use super::sound::{self, EmptyReason, Similar, SoundLibrary};
use crate::sources::tag_health::Debounce;
pub use crate::sources::tag_health::Timing;

/// How long a first read waits for the first pass.
pub const FIRST_PASS_WAIT: Duration = Duration::from_secs(60);
/// How long `local_sound_mixes` waits for the recompute it asked for; past it, it
/// answers from the cache (the event follows when the pass ends).
pub const SOUND_PASS_WAIT: Duration = Duration::from_secs(10);

/// The current-version analyses a pass read: the rows read (parsed or not) and the
/// parsed features by track id.
pub type Analyses = (u64, Vec<(String, MixFeatures)>);

/// What the service needs from the app. Tests substitute a fake.
pub trait MixHost: Send + Sync + 'static {
    /// One row per track of the open index; `None` when Local has none (off, not set up,
    /// still opening, released). Blocking, on the service's thread.
    fn library(&self) -> Result<Option<Vec<MixTrack>>, String>;
    /// Every current-version analysis of the open index, parsed (`features::read`);
    /// `None` when Local has no index. Blocking, on the service's thread.
    fn analyses(&self) -> Result<Option<Analyses>, String>;
    /// How many current-version analyses the index holds now (`analysis::counts`, one
    /// cheap read); `None` without an index. Blocking, on the reader's plain thread.
    fn analysed_count(&self) -> Option<u64>;
    /// Whether `track` has a current-version analysis in the index now (one row);
    /// false without an index. Blocking, on the reader's plain thread.
    fn is_analysed(&self, track: &str) -> bool;
    /// *Analyse library* is on.
    fn analysis_on(&self) -> bool;
    /// The history's plays of local tracks. Blocking.
    fn plays(&self) -> Vec<Play>;
    /// The history's plays of other sources, which count for the library's own copy of a
    /// song (`rules::matched_plays`). Blocking.
    fn other_plays(&self) -> Vec<OtherPlay>;
    /// Now, in Unix seconds.
    fn now(&self) -> i64;
    /// The local offset from UTC in force at `now`, seconds east.
    fn utc_offset(&self, now: i64) -> i64;
    /// The hour the mixes' day starts at (`[local] mixes_day_start_hour`).
    fn day_start_hour(&self) -> u32;
    /// The shelves changed.
    fn changed(&self);
}

/// A mix asked by id: its shelf (its tracks in the day's order, possibly none) and why
/// it has none, when it is a *Similar vibe* mix that cannot be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixAnswer {
    pub shelf: Shelf,
    pub reason: Option<EmptyReason>,
}

/// The rows, plays and analyses a pass read, and the shelves they make on one day.
#[derive(Debug, Clone, PartialEq)]
pub struct MixSnapshot {
    library: Arc<Vec<MixTrack>>,
    plays: Arc<Vec<Play>>,
    sound: Arc<SoundLibrary>,
    /// The "now" the shelves were made at.
    now: i64,
    /// The mixes' day of `now` (`rules::day_of`).
    day: i64,
    shelves: Vec<Shelf>,
    artist_shelves: Vec<Shelf>,
    sound_shelves: Vec<Shelf>,
}

impl MixSnapshot {
    fn make(
        library: Arc<Vec<MixTrack>>,
        plays: Arc<Vec<Play>>,
        sound: Arc<SoundLibrary>,
        now: i64,
        day: i64,
    ) -> Self {
        let shelves = rules::compute(&library, &plays, now, day);
        let artist_shelves = rules::artist_shelves(&library, &plays, now, day);
        let sound_shelves = sound::compute(&library, &plays, &sound, now, day);
        Self {
            library,
            plays,
            sound,
            now,
            day,
            shelves,
            artist_shelves,
            sound_shelves,
        }
    }

    fn empty(now: i64, day: i64) -> Self {
        Self::make(Arc::default(), Arc::default(), Arc::default(), now, day)
    }

    /// The rule shelves, in Home's order.
    pub fn shelves(&self) -> &[Shelf] {
        &self.shelves
    }

    /// The artist mixes the Mixes page lists (`rules::artist_shelves`).
    pub fn artist_shelves(&self) -> &[Shelf] {
        &self.artist_shelves
    }

    /// The sound shelves (`sound::compute`), in Home's order.
    pub fn sound_shelves(&self) -> &[Shelf] {
        &self.sound_shelves
    }

    /// The analyses the shelves were made with.
    pub fn sound(&self) -> &SoundLibrary {
        &self.sound
    }

    /// The day the shelves were made on.
    pub fn day(&self) -> i64 {
        self.day
    }

    /// The same rows, plays and analyses on another day.
    fn rolled(&self, now: i64, day: i64) -> Self {
        Self::make(
            Arc::clone(&self.library),
            Arc::clone(&self.plays),
            Arc::clone(&self.sound),
            now,
            day,
        )
    }

    /// A mix by id: a listed shelf, an artist's or a *Similar vibe* (both made on
    /// demand). `analysis_on` words why a seed that is not analysed has no mix.
    pub fn mix(&self, id: &str, analysis_on: bool) -> Option<MixAnswer> {
        let found = |shelf: Shelf| MixAnswer {
            shelf,
            reason: None,
        };
        if let Some(shelf) = self
            .shelves
            .iter()
            .chain(&self.sound_shelves)
            .find(|shelf| shelf.id == id)
        {
            return Some(found(shelf.clone()));
        }
        if let Some(artist) = id.strip_prefix("artist:") {
            return rules::artist_mix(&self.library, &self.plays, artist, self.now, self.day)
                .map(found);
        }
        let seed = sound::similar_seed(id)?;
        match sound::similar(&self.library, &self.sound, seed, analysis_on) {
            Similar::Missing => None,
            Similar::Empty(shelf, reason) => Some(MixAnswer {
                shelf,
                reason: Some(reason),
            }),
            Similar::Mix(shelf) => Some(found(shelf)),
        }
    }
}

struct State {
    debounce: Debounce,
    index_dirty: bool,
    /// The analyses are re-read by the next pass (the analysed count moved).
    features_dirty: bool,
    /// The next pass tells the UI even if the shelves did not change (the day's start
    /// hour was changed).
    announce_next: bool,
    /// Passes finished, failed ones included: a reader waiting for a pass it asked for
    /// watches this.
    passes: u64,
    cache: Option<Arc<MixSnapshot>>,
    computing: bool,
    /// No pass runs (Local is being removed); [`MixService::resume`] ends it.
    paused: bool,
    stopping: bool,
    /// Bumped by [`MixService::clear`]: a pass that started before it is dropped, so it
    /// cannot put back the shelves the clear removed.
    generation: u64,
}

struct Shared {
    host: Arc<dyn MixHost>,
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

impl Shared {
    /// The mixes' day of `now`, with the offset and start hour the host reports now.
    fn day(&self, now: i64) -> i64 {
        rules::day_of(now, self.host.utc_offset(now), self.host.day_start_hour())
    }
}

/// The service. Cheap to hold; the thread ends when it is dropped.
pub struct MixService {
    shared: Arc<Shared>,
}

impl MixService {
    pub fn start(host: Arc<dyn MixHost>, timing: Timing) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            host,
            timing,
            state: Mutex::new(State {
                debounce: Debounce::default(),
                index_dirty: false,
                features_dirty: false,
                announce_next: false,
                passes: 0,
                cache: None,
                computing: false,
                paused: false,
                stopping: false,
                generation: 0,
            }),
            changed: Condvar::new(),
            scanned: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("oxitide-mixes".to_owned())
            .spawn(move || run(&worker))?;
        Ok(Self { shared })
    }

    /// The index changed (a tag job, a restore, a folder removed, missing tracks
    /// forgotten): re-read it once the notes go quiet.
    pub fn note_index(&self) {
        let mut state = lock(&self.shared.state);
        state.index_dirty = true;
        state.debounce.note(Instant::now());
        drop(state);
        self.shared.changed.notify_all();
    }

    /// A scan ended. It notes when it changed something, and always the first of the run.
    pub fn note_scan(&self, changed: bool) {
        let first = !self.shared.scanned.swap(true, Ordering::SeqCst);
        if changed || first {
            self.note_index();
        }
    }

    /// The history grew or was cleared: re-run the rules over the rows already read.
    pub fn note_plays(&self) {
        let mut state = lock(&self.shared.state);
        state.debounce.note(Instant::now());
        drop(state);
        self.shared.changed.notify_all();
    }

    /// The hour the day starts at changed: a pass re-makes the shelves for the day as it
    /// now falls (the rows already read) and tells the UI, changed or not.
    pub fn note_day(&self) {
        let mut state = lock(&self.shared.state);
        state.announce_next = true;
        state.debounce.demand(Instant::now(), self.shared.timing);
        drop(state);
        self.shared.changed.notify_all();
    }

    /// The last pass, computing the first one on demand, and re-made for today when the
    /// day changed since. `None` when the service was shut down or the first pass did not
    /// finish in `wait`. Blocking: a plain thread.
    pub fn current(&self, wait: Duration) -> Option<Arc<MixSnapshot>> {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        let mut asked = false;
        loop {
            if let Some(cache) = &state.cache {
                let now = self.shared.host.now();
                let today = self.shared.day(now);
                if today == cache.day() {
                    return Some(Arc::clone(cache));
                }
                // A new day: the same rows, today's shuffle. In memory, so cheap.
                let rolled = Arc::new(cache.rolled(now, today));
                state.cache = Some(Arc::clone(&rolled));
                drop(state);
                self.shared.host.changed();
                return Some(rolled);
            }
            if state.stopping || state.paused {
                return None;
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            if !asked {
                state.index_dirty = true;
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

    /// One mix by id (see [`MixSnapshot::mix`]), and the snapshot it came from (its
    /// analyses order a flow page). A *Similar vibe* mix the cached pass leaves empty asks
    /// for the analyses again first when they could fill it (`waiting_on_analyses`), so
    /// its page fills as the library is analysed. Blocking: a plain thread.
    pub fn mix(&self, id: &str, wait: Duration) -> Option<(MixAnswer, Arc<MixSnapshot>)> {
        let snapshot = self.current(wait)?;
        let analysis_on = self.shared.host.analysis_on();
        let answer = snapshot.mix(id, analysis_on)?;
        if answer.reason.is_some() && self.waiting_on_analyses(id, &snapshot) {
            let refreshed = self.reread_analyses(SOUND_PASS_WAIT).unwrap_or(snapshot);
            let answer = refreshed.mix(id, analysis_on)?;
            return Some((answer, refreshed));
        }
        Some((answer, snapshot))
    }

    /// Whether the analyses have moved on from `snapshot` in a way the empty *Similar
    /// vibe* mix `id` can use: its seed is analysed and the count differs. Without the
    /// seed's analysis no number of other tracks fills it, so nothing is re-read for
    /// them.
    fn waiting_on_analyses(&self, id: &str, snapshot: &MixSnapshot) -> bool {
        let Some(seed) = sound::similar_seed(id) else {
            return false;
        };
        self.shared
            .host
            .analysed_count()
            .is_some_and(|count| count != snapshot.sound().rows)
            && self.shared.host.is_analysed(seed)
    }

    /// The pass for the sound shelves, and the analysed count now: the cached pass,
    /// unless the count moved enough since it was made ([`sound::needs_recompute`]),
    /// when it asks a pass that re-reads the analyses and waits up to `SOUND_PASS_WAIT`
    /// for it (else answers the cached one). Blocking: a plain thread.
    pub fn sound(&self, wait: Duration) -> Option<(Arc<MixSnapshot>, u64)> {
        let snapshot = self.current(wait)?;
        let Some(count) = self.shared.host.analysed_count() else {
            let rows = snapshot.sound().rows;
            return Some((snapshot, rows));
        };
        if !sound::needs_recompute(snapshot.sound().rows, count) {
            return Some((snapshot, count));
        }
        let refreshed = self.reread_analyses(SOUND_PASS_WAIT).unwrap_or(snapshot);
        Some((refreshed, count))
    }

    /// Asks a pass that re-reads the analyses and waits up to `wait` for it to end.
    /// The cached pass then (the new one, or the old one past `wait`).
    fn reread_analyses(&self, wait: Duration) -> Option<Arc<MixSnapshot>> {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.shared.state);
        let before = state.passes;
        state.features_dirty = true;
        state.debounce.demand(Instant::now(), self.shared.timing);
        self.shared.changed.notify_all();
        while state.passes == before && !state.stopping && !state.paused {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        state.cache.clone()
    }

    /// The cached pass, if there is one, without waiting.
    #[cfg(test)]
    pub fn cached(&self) -> Option<Arc<MixSnapshot>> {
        lock(&self.shared.state).cache.clone()
    }

    /// Local's data was removed: there are no shelves from now on.
    pub fn clear(&self) {
        let now = self.shared.host.now();
        let empty = Arc::new(MixSnapshot::empty(now, self.shared.day(now)));
        {
            let mut state = lock(&self.shared.state);
            state.cache = Some(empty);
            state.debounce = Debounce::default();
            state.index_dirty = false;
            state.features_dirty = false;
            state.generation += 1;
        }
        self.shared.changed.notify_all();
        self.shared.host.changed();
    }

    /// Stops passes and waits up to `wait` for one in flight to end, so the index it holds
    /// is released. Returns whether no pass is running now; if one is, passes stay stopped
    /// until [`MixService::resume`].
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

    /// Lets passes run again after a [`MixService::pause`] whose removal did not happen.
    pub fn resume(&self) {
        lock(&self.shared.state).paused = false;
        self.shared.changed.notify_all();
    }
}

impl Drop for MixService {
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
        let reread;
        let reanalyse;
        let forced;
        let generation;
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
            reread = state.index_dirty || state.cache.is_none();
            reanalyse = reread || state.features_dirty;
            forced = state.announce_next;
            state.index_dirty = false;
            state.features_dirty = false;
            state.announce_next = false;
            state.computing = true;
            generation = state.generation;
        }

        let previous = lock(&shared.state).cache.clone();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            pass(shared, previous.as_deref(), reread, reanalyse)
        }))
        .unwrap_or_else(|_| Err("the pass panicked".to_owned()));
        let announce;
        {
            let mut state = lock(&shared.state);
            state.computing = false;
            state.passes += 1;
            match outcome {
                // Cleared while it ran: its shelves are the removed library's.
                _ if state.generation != generation => announce = false,
                Ok(snapshot) => {
                    announce = forced
                        || state.cache.as_ref().is_none_or(|old| {
                            old.shelves != snapshot.shelves
                                || old.artist_shelves != snapshot.artist_shelves
                                || old.sound_shelves != snapshot.sound_shelves
                        });
                    state.cache = Some(Arc::new(snapshot));
                }
                Err(error) => {
                    // An index or database error: it names no tag value.
                    tracing::warn!("the mixes pass failed: {error}");
                    // A failed read is tried again with the next note.
                    state.index_dirty |= reread;
                    state.features_dirty |= reanalyse;
                    announce = forced;
                    // A failed first pass still answers, so a reader does not wait for ever.
                    if state.cache.is_none() {
                        let now = shared.host.now();
                        state.cache = Some(Arc::new(MixSnapshot::empty(now, shared.day(now))));
                    }
                }
            }
        }
        shared.changed.notify_all();
        if announce {
            shared.host.changed();
        }
    }
}

/// One pass: the rows and the analyses (each re-read, or the cached ones), the plays,
/// the shelves.
fn pass(
    shared: &Shared,
    previous: Option<&MixSnapshot>,
    reread: bool,
    reanalyse: bool,
) -> Result<MixSnapshot, String> {
    let library = match previous {
        Some(previous) if !reread => Arc::clone(&previous.library),
        _ => match shared.host.library()? {
            Some(rows) => Arc::new(rows),
            None => Arc::default(),
        },
    };
    let analyses = match previous {
        Some(previous) if !reanalyse => Arc::clone(&previous.sound),
        _ => match shared.host.analyses()? {
            Some((rows, features)) => Arc::new(SoundLibrary::new(rows, features)),
            None => Arc::default(),
        },
    };
    let mut plays = shared.host.plays();
    plays.extend(rules::matched_plays(&library, &shared.host.other_plays()));
    let plays = Arc::new(plays);
    let now = shared.host.now();
    Ok(MixSnapshot::make(
        library,
        plays,
        analyses,
        now,
        shared.day(now),
    ))
}

#[cfg(test)]
mod tests;
