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

use super::rules::{self, Play, Shelf};
use crate::sources::tag_health::Debounce;
pub use crate::sources::tag_health::Timing;

/// How long a first read waits for the first pass.
pub const FIRST_PASS_WAIT: Duration = Duration::from_secs(60);

/// What the service needs from the app. Tests substitute a fake.
pub trait MixHost: Send + Sync + 'static {
    /// One row per track of the open index; `None` when Local has none (off, not set up,
    /// still opening, released). Blocking, on the service's thread.
    fn library(&self) -> Result<Option<Vec<MixTrack>>, String>;
    /// The history's plays of local tracks. Blocking.
    fn plays(&self) -> Vec<Play>;
    /// Now, in Unix seconds.
    fn now(&self) -> i64;
    /// The shelves changed.
    fn changed(&self);
}

/// The rows and plays a pass read, and the shelves they make on one day.
#[derive(Debug, Clone, PartialEq)]
pub struct MixSnapshot {
    library: Arc<Vec<MixTrack>>,
    plays: Arc<Vec<Play>>,
    /// The "now" the shelves were made at.
    now: i64,
    shelves: Vec<Shelf>,
}

impl MixSnapshot {
    fn make(library: Arc<Vec<MixTrack>>, plays: Arc<Vec<Play>>, now: i64) -> Self {
        let shelves = rules::compute(&library, &plays, now);
        Self {
            library,
            plays,
            now,
            shelves,
        }
    }

    fn empty(now: i64) -> Self {
        Self::make(Arc::default(), Arc::default(), now)
    }

    /// The shelves, in Home's order.
    pub fn shelves(&self) -> &[Shelf] {
        &self.shelves
    }

    /// The day the shelves were made on.
    pub fn day(&self) -> i64 {
        rules::day_of(self.now)
    }

    /// The same rows and plays on another day.
    fn rolled(&self, now: i64) -> Self {
        Self::make(Arc::clone(&self.library), Arc::clone(&self.plays), now)
    }

    /// A mix by id: a listed shelf, or an artist's (made on demand).
    pub fn mix(&self, id: &str) -> Option<Shelf> {
        if let Some(shelf) = self.shelves.iter().find(|shelf| shelf.id == id) {
            return Some(shelf.clone());
        }
        let artist = id.strip_prefix("artist:")?;
        rules::artist_mix(&self.library, &self.plays, artist, self.now)
    }
}

struct State {
    debounce: Debounce,
    index_dirty: bool,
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
                if rules::day_of(now) == cache.day() {
                    return Some(Arc::clone(cache));
                }
                // A new day: the same rows, today's shuffle. In memory, so cheap.
                let rolled = Arc::new(cache.rolled(now));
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

    /// One mix by id (see [`MixSnapshot::mix`]).
    pub fn mix(&self, id: &str, wait: Duration) -> Option<Shelf> {
        self.current(wait)?.mix(id)
    }

    /// The cached pass, if there is one, without waiting.
    #[cfg(test)]
    pub fn cached(&self) -> Option<Arc<MixSnapshot>> {
        lock(&self.shared.state).cache.clone()
    }

    /// Local's data was removed: there are no shelves from now on.
    pub fn clear(&self) {
        let empty = Arc::new(MixSnapshot::empty(self.shared.host.now()));
        {
            let mut state = lock(&self.shared.state);
            state.cache = Some(empty);
            state.debounce = Debounce::default();
            state.index_dirty = false;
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
            state.index_dirty = false;
            state.computing = true;
            generation = state.generation;
        }

        let previous = lock(&shared.state).cache.clone();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            pass(shared, previous.as_deref(), reread)
        }))
        .unwrap_or_else(|_| Err("the pass panicked".to_owned()));
        let announce;
        {
            let mut state = lock(&shared.state);
            state.computing = false;
            match outcome {
                // Cleared while it ran: its shelves are the removed library's.
                _ if state.generation != generation => announce = false,
                Ok(snapshot) => {
                    announce = state
                        .cache
                        .as_ref()
                        .is_none_or(|old| old.shelves != snapshot.shelves);
                    state.cache = Some(Arc::new(snapshot));
                }
                Err(error) => {
                    // An index or database error: it names no tag value.
                    tracing::warn!("the mixes pass failed: {error}");
                    // A failed read is tried again with the next note.
                    state.index_dirty |= reread;
                    announce = false;
                    // A failed first pass still answers, so a reader does not wait for ever.
                    if state.cache.is_none() {
                        state.cache = Some(Arc::new(MixSnapshot::empty(shared.host.now())));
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

/// One pass: the rows (re-read, or the cached ones), the plays, the shelves.
fn pass(
    shared: &Shared,
    previous: Option<&MixSnapshot>,
    reread: bool,
) -> Result<MixSnapshot, String> {
    let library = match previous {
        Some(previous) if !reread => Arc::clone(&previous.library),
        _ => match shared.host.library()? {
            Some(rows) => Arc::new(rows),
            None => Arc::default(),
        },
    };
    let plays = Arc::new(shared.host.plays());
    Ok(MixSnapshot::make(library, plays, shared.host.now()))
}

#[cfg(test)]
mod tests;
