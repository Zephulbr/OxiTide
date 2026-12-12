//! Track maps for the engine (AM2-D3): kept in memory, cached on disk in the
//! app's cache folder (gzip JSON), and computed in the background from a
//! track's own audio file: a local file, or a TIDAL track's committed cache
//! file. Computed on this machine only; the rule "never fetch tempo or beat
//! data" holds.
//!
//! One analysis thread, started on the first request, at normal priority
//! (never raised: it does not feed the device). It loads Beat This! once
//! and maps one file at a time, newest request first; a queue longer than
//! `QUEUE_MAX` drops its oldest requests (the current and next track are
//! what matter).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};

use oxitide_core::TrackRef;
use serde::Serialize;

use super::beats::{BeatModel, ModelSize};
use super::map::TrackMap;

/// Maps kept in memory.
const MEMORY_MAPS: usize = 12;
/// Requests waiting at most; older ones are dropped.
const QUEUE_MAX: usize = 4;

/// What the store is doing, for the Settings readout.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MapStatus {
    /// The beat model files are where the store looks for them.
    pub model_ready: bool,
    /// Maps computed since start, and failures.
    pub mapped: u32,
    pub failed: u32,
    /// The track being mapped now.
    pub busy: Option<String>,
    pub last_error: Option<String>,
}

struct Jobs {
    queue: VecDeque<(String, PathBuf)>,
    started: bool,
}

struct Shared {
    models: Option<PathBuf>,
    dir: Option<PathBuf>,
    memory: Mutex<VecDeque<(String, Arc<TrackMap>)>>,
    jobs: Mutex<Jobs>,
    wake: Condvar,
    status: Mutex<MapStatus>,
}

/// The engine's maps. Cheap to clone (shared).
#[derive(Clone)]
pub struct MapStore {
    shared: Arc<Shared>,
}

fn key_of(track: &TrackRef) -> String {
    track.as_str().to_string()
}

/// FNV-1a 64 of a key, for its file name.
fn file_name(key: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}.map.json.gz")
}

/// The model to load from `dir`: the full one when present, else the small.
fn model_in(dir: &Path) -> Option<ModelSize> {
    if !dir.join("mel_spectrogram.onnx").is_file() {
        return None;
    }
    [ModelSize::Full, ModelSize::Small]
        .into_iter()
        .find(|size| dir.join(size.file_name()).is_file())
}

impl MapStore {
    /// `models`: the folder with the Beat This! ONNX files (none: maps are
    /// only read, never computed). `dir`: the disk cache (none: memory only).
    pub fn new(models: Option<PathBuf>, dir: Option<PathBuf>) -> Self {
        let model_ready = models.as_deref().and_then(model_in).is_some();
        if let Some(dir) = dir.as_ref() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self {
            shared: Arc::new(Shared {
                models,
                dir,
                memory: Mutex::new(VecDeque::new()),
                jobs: Mutex::new(Jobs {
                    queue: VecDeque::new(),
                    started: false,
                }),
                wake: Condvar::new(),
                status: Mutex::new(MapStatus {
                    model_ready,
                    ..MapStatus::default()
                }),
            }),
        }
    }

    pub fn status(&self) -> MapStatus {
        self.shared.status.lock().unwrap().clone()
    }

    /// The map of `track`, from memory or the disk cache.
    pub fn get(&self, track: &TrackRef) -> Option<Arc<TrackMap>> {
        self.shared.get(&key_of(track))
    }

    /// Keep `map` for `track` (memory and disk).
    pub fn insert(&self, track: &TrackRef, map: TrackMap) -> Arc<TrackMap> {
        self.shared.insert(&key_of(track), map)
    }

    /// Map `track` from the audio file at `path` in the background, unless
    /// its map is known or already waiting.
    pub fn request(&self, track: &TrackRef, path: &Path) {
        let key = key_of(track);
        if self.shared.models.is_none() || self.shared.get(&key).is_some() {
            return;
        }
        let mut jobs = self.shared.jobs.lock().unwrap();
        if jobs.queue.iter().any(|(k, _)| *k == key)
            || self.shared.status.lock().unwrap().busy.as_deref() == Some(key.as_str())
        {
            return;
        }
        jobs.queue.push_back((key, path.to_path_buf()));
        while jobs.queue.len() > QUEUE_MAX {
            jobs.queue.pop_front();
        }
        if !jobs.started {
            jobs.started = true;
            let shared = self.shared.clone();
            let spawned = std::thread::Builder::new()
                .name("oxitide-automix2-maps".into())
                .spawn(move || shared.run());
            if spawned.is_err() {
                jobs.started = false;
                jobs.queue.clear();
            }
        }
        drop(jobs);
        self.shared.wake.notify_one();
    }
}

impl Shared {
    fn get(&self, key: &str) -> Option<Arc<TrackMap>> {
        {
            let mut memory = self.memory.lock().unwrap();
            if let Some(i) = memory.iter().position(|(k, _)| k == key) {
                let entry = memory.remove(i)?;
                let map = entry.1.clone();
                memory.push_back(entry);
                return Some(map);
            }
        }
        let map = self.read_disk(key)?;
        Some(self.remember(key, Arc::new(map)))
    }

    fn remember(&self, key: &str, map: Arc<TrackMap>) -> Arc<TrackMap> {
        let mut memory = self.memory.lock().unwrap();
        memory.retain(|(k, _)| k != key);
        memory.push_back((key.to_string(), map.clone()));
        while memory.len() > MEMORY_MAPS {
            memory.pop_front();
        }
        map
    }

    fn insert(&self, key: &str, map: TrackMap) -> Arc<TrackMap> {
        self.write_disk(key, &map);
        self.remember(key, Arc::new(map))
    }

    fn read_disk(&self, key: &str) -> Option<TrackMap> {
        let path = self.dir.as_ref()?.join(file_name(key));
        let file = std::fs::File::open(path).ok()?;
        let mut json = String::new();
        flate2::read::GzDecoder::new(file)
            .read_to_string(&mut json)
            .ok()?;
        TrackMap::from_json(&json)
    }

    fn write_disk(&self, key: &str, map: &TrackMap) {
        let Some(dir) = self.dir.as_ref() else {
            return;
        };
        let path = dir.join(file_name(key));
        let part = path.with_extension("part");
        let written = std::fs::File::create(&part).and_then(|file| {
            let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            gz.write_all(map.to_json().as_bytes())?;
            gz.finish()?.sync_all()
        });
        match written.and_then(|_| std::fs::rename(&part, &path)) {
            Ok(()) => {}
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                tracing::warn!("AutoMix2 map cache write failed: {e}");
            }
        }
    }

    /// The analysis thread: newest request first, one at a time.
    fn run(self: Arc<Self>) {
        let mut model: Option<BeatModel> = None;
        let cancel = AtomicBool::new(false);
        loop {
            let (key, path) = {
                let mut jobs = self.jobs.lock().unwrap();
                loop {
                    if let Some(job) = jobs.queue.pop_back() {
                        break job;
                    }
                    jobs = self.wake.wait(jobs).unwrap();
                }
            };
            if self.get(&key).is_some() {
                continue;
            }
            if model.is_none() {
                let Some(dir) = self.models.as_ref() else {
                    continue;
                };
                match model_in(dir)
                    .ok_or_else(|| "no Beat This! model".to_string())
                    .and_then(|size| BeatModel::load(dir, size))
                {
                    Ok(m) => model = Some(m),
                    Err(e) => {
                        tracing::warn!("AutoMix2 cannot map tracks: {e}");
                        let mut status = self.status.lock().unwrap();
                        status.model_ready = false;
                        status.last_error = Some(e);
                        continue;
                    }
                }
            }
            let Some(m) = model.as_mut() else {
                continue;
            };
            self.status.lock().unwrap().busy = Some(key.clone());
            let started = std::time::Instant::now();
            let result = super::analyze_path(&path, m, &cancel);
            let mut status = self.status.lock().unwrap();
            status.busy = None;
            match result {
                Ok(map) => {
                    status.mapped += 1;
                    drop(status);
                    tracing::info!(
                        "AutoMix2 mapped {key}: {:.0} BPM, steady {:.2}, {} beats, in {:.1?}",
                        map.tempo_bpm,
                        map.steadiness,
                        map.units.iter().filter(|u| u.real).count(),
                        started.elapsed()
                    );
                    self.insert(&key, map);
                }
                Err(e) => {
                    status.failed += 1;
                    status.last_error = Some(e.to_string());
                    drop(status);
                    tracing::warn!("AutoMix2 could not map {key}: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automix2::structure::tests::synthetic_map;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxitide-am2-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn maps_survive_on_disk_and_memory_keeps_the_newest() {
        let dir = temp_dir("disk");
        let track = TrackRef::new("local", "abc").unwrap();
        let map = synthetic_map(60.0, 120.0, 8, |_| -10.0);
        let store = MapStore::new(None, Some(dir.clone()));
        store.insert(&track, map.clone());
        // A fresh store reads it back from disk.
        let again = MapStore::new(None, Some(dir.clone()));
        let read = again.get(&track).expect("from disk");
        assert_eq!(read.units.len(), map.units.len());
        assert!((read.duration_s - map.duration_s).abs() < 1e-9);
        // Memory keeps at most MEMORY_MAPS.
        let mem = MapStore::new(None, None);
        for i in 0..MEMORY_MAPS + 3 {
            mem.insert(
                &TrackRef::new("local", &format!("t{i}")).unwrap(),
                map.clone(),
            );
        }
        assert!(mem.get(&TrackRef::new("local", "t0").unwrap()).is_none());
        assert!(mem
            .get(&TrackRef::new("local", &format!("t{}", MEMORY_MAPS + 2)).unwrap())
            .is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_model_requests_do_nothing() {
        let store = MapStore::new(None, None);
        store.request(
            &TrackRef::new("local", "x").unwrap(),
            Path::new("nope.flac"),
        );
        assert!(!store.status().model_ready);
        assert!(!store.shared.jobs.lock().unwrap().started);
    }
}
