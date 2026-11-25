//! The engine's stored measures (V2 T42's `MeasureSource`), answered from memory only.
//!
//! The engine asks on the playback worker at an AutoMix transition, so the answer is a
//! hash lookup in a map that is **swapped whole**: a loader builds the next map off any
//! lock and replaces the pointer, and a question clones the pointer under a lock held for
//! nothing else. Neither the analysis job nor the loader ever holds that lock across a
//! read, a parse or a decode.
//!
//! The map holds the stored measures of the *wanted* tracks only: the current track and the
//! next few local ones (`watch::window`). The analysis service's helper thread loads them
//! when the window changes and when the job stores a track that is in it; only rows of
//! the current [`ANALYSIS_VERSION`] that pass `TrackAnalysis::from_json` are kept. A miss is
//! `None`, so that side is measured live; a TIDAL ref is always `None`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use oxitide_audio::analysis::{MeasureSource, StoredMeasures, TrackAnalysis, ANALYSIS_VERSION};
use oxitide_core::TrackRef;
use oxitide_local::analysis::StoredRow;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;

type Map = HashMap<String, Arc<StoredMeasures>>;

struct Want {
    ids: Arc<Vec<String>>,
    /// Bumped whenever what should be loaded changed.
    generation: u64,
}

/// The cache. Lives as long as the Local source (the whole process); the engine holds a
/// clone of the `Arc` from startup.
pub struct MeasureCache {
    map: Mutex<Arc<Map>>,
    want: Mutex<Want>,
}

impl Default for MeasureCache {
    fn default() -> Self {
        Self {
            map: Mutex::new(Arc::new(Map::new())),
            want: Mutex::new(Want {
                ids: Arc::new(Vec::new()),
                generation: 0,
            }),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl MeasureCache {
    /// The tracks to keep loaded (audio key ids). Returns whether that changed, so the
    /// caller wakes the loader.
    pub fn want(&self, ids: Arc<Vec<String>>) -> bool {
        let mut want = lock(&self.want);
        if *want.ids == *ids {
            return false;
        }
        want.ids = ids;
        want.generation += 1;
        true
    }

    /// A wanted track's stored analysis changed: load again. Returns whether `id` is
    /// wanted (nothing to do otherwise).
    pub fn stored(&self, id: &str) -> bool {
        let mut want = lock(&self.want);
        if !want.ids.iter().any(|wanted| wanted == id) {
            return false;
        }
        want.generation += 1;
        true
    }

    /// What to load, and its generation.
    pub fn wanted(&self) -> (u64, Arc<Vec<String>>) {
        let want = lock(&self.want);
        (want.generation, Arc::clone(&want.ids))
    }

    /// Replaces the map with the measures of `rows` (each parsed and checked; a row that
    /// fails is left out, so that track is measured live).
    pub fn load(&self, rows: &[StoredRow]) {
        let map: Map = rows
            .iter()
            .filter_map(|row| {
                let analysis = TrackAnalysis::from_json(&row.features)?;
                Some((row.track.clone(), Arc::new(analysis.measures())))
            })
            .collect();
        let old = std::mem::replace(&mut *lock(&self.map), Arc::new(map));
        // The old map (and the measures nobody else holds) goes after the lock is released.
        drop(old);
    }

    /// Local's data is gone: nothing is answered any more.
    pub fn clear(&self) {
        let old = std::mem::replace(&mut *lock(&self.map), Arc::new(Map::new()));
        drop(old);
    }

    /// The loaded tracks.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        lock(&self.map).len()
    }
}

impl MeasureSource for MeasureCache {
    fn measures(&self, track: &TrackRef) -> Option<Arc<StoredMeasures>> {
        if !track.is_source(LOCAL_SOURCE_KEY) {
            return None;
        }
        let map = Arc::clone(&lock(&self.map));
        map.get(track.id()).cloned()
    }
}

/// The version the loader asks for: rows of any other version are never loaded.
pub const VERSION: u32 = ANALYSIS_VERSION;

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use oxitide_audio::analysis::analyze_track;

    use super::*;

    /// A real analysis of 5 s of a fading tone, as JSON.
    pub(crate) fn analysis_json() -> String {
        let rate = 8_000u32;
        let frames = rate as usize * 5;
        let samples: Vec<f32> = (0..frames)
            .map(|i| {
                let fade = 1.0 - i as f32 / frames as f32;
                0.4 * fade * (i as f32 * 0.07).sin()
            })
            .collect();
        analyze_track(rate, 1, samples.chunks(1024), &AtomicBool::new(false))
            .expect("analysis")
            .to_json()
    }

    fn row(track: &str, features: &str) -> StoredRow {
        StoredRow {
            track: track.to_owned(),
            features: features.to_owned(),
        }
    }

    fn local(id: &str) -> TrackRef {
        TrackRef::parse(&format!("local:{id}")).unwrap()
    }

    #[test]
    fn a_loaded_track_is_answered_and_a_miss_a_tidal_ref_or_a_bad_row_is_not() {
        let cache = MeasureCache::default();
        assert!(cache.measures(&local("a")).is_none(), "nothing loaded yet");
        let json = analysis_json();
        cache.load(&[
            row("a", &json),
            row("bad", "{\"duration_s\": 1}"),
            row("garbage", "not json"),
        ]);
        let found = cache.measures(&local("a")).expect("loaded");
        assert!(found.is_valid());
        assert!(
            (found.duration_s - 5.0).abs() < 0.01,
            "{}",
            found.duration_s
        );
        assert!(cache.measures(&local("bad")).is_none(), "fails from_json");
        assert!(cache.measures(&local("garbage")).is_none());
        assert!(cache.measures(&local("missing")).is_none());
        assert!(
            cache.measures(&TrackRef::tidal(1)).is_none(),
            "TIDAL is always live"
        );
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert!(cache.measures(&local("a")).is_none());
    }

    #[test]
    fn the_window_and_a_store_inside_it_ask_for_a_load() {
        let cache = MeasureCache::default();
        let (start, _) = cache.wanted();
        assert!(cache.want(Arc::new(vec!["a".to_owned(), "b".to_owned()])));
        assert!(
            !cache.want(Arc::new(vec!["a".to_owned(), "b".to_owned()])),
            "unchanged"
        );
        assert!(cache.stored("b"));
        assert!(!cache.stored("c"), "not wanted");
        let (generation, ids) = cache.wanted();
        assert_eq!(generation, start + 2);
        assert_eq!(*ids, ["a", "b"]);
    }

    /// The engine's question on a loaded cache: a pointer clone and a hash lookup, far
    /// under the ~200 ms device ring (bound: 1 ms a question on average over many, with a
    /// generous margin for a loaded CI runner and a debug build).
    #[test]
    fn a_question_answers_well_within_its_bound() {
        let cache = MeasureCache::default();
        let json = analysis_json();
        let rows: Vec<StoredRow> = (0..5).map(|i| row(&format!("t{i}"), &json)).collect();
        cache.load(&rows);
        let refs: Vec<TrackRef> = (0..10).map(|i| local(&format!("t{i}"))).collect();
        let questions = 20_000;
        let started = Instant::now();
        let mut hits = 0;
        for i in 0..questions {
            if cache.measures(&refs[i % refs.len()]).is_some() {
                hits += 1;
            }
        }
        let per_question = started.elapsed() / questions as u32;
        assert_eq!(hits, questions / 2);
        assert!(
            per_question < Duration::from_millis(1),
            "{per_question:?} a question"
        );
    }

    /// A loader swapping maps never makes a question wait for the parse: the question
    /// takes only the pointer lock, which the loader holds for the swap alone.
    #[test]
    fn questions_are_answered_while_a_loader_keeps_reloading() {
        let cache = Arc::new(MeasureCache::default());
        let json = analysis_json();
        let rows: Vec<StoredRow> = (0..5).map(|i| row(&format!("t{i}"), &json)).collect();
        cache.load(&rows);
        let stop = Arc::new(AtomicBool::new(false));
        let loader = {
            let cache = Arc::clone(&cache);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    cache.load(&rows);
                }
            })
        };
        let questions = 2_000u32;
        let started = Instant::now();
        for _ in 0..questions {
            assert!(cache.measures(&local("t1")).is_some());
        }
        let per_question = started.elapsed() / questions;
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        loader.join().unwrap();
        // A question never waits for a parse of five analyses (each takes far longer than
        // this); the mean, not the worst one, so a preempted question cannot flake it.
        assert!(
            per_question < Duration::from_millis(1),
            "{per_question:?} a question"
        );
    }
}
