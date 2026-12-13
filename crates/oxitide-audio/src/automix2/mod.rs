//! AutoMix2 (spec `2026-12-12-oxitide-automix2-design.md`): planned,
//! phrase-aware transitions with a measured smoothness score. A separate
//! feature beside AutoMix (`crate::automix`), which it falls back to and is
//! benchmarked against; nothing here changes AutoMix's behaviour.
//!
//! - `signal`: shared DSP primitives (decimation, STFT, mel/chroma, peaks,
//!   K-weighting).
//! - `beats`: Beat This! beats and downbeats on `rten` (pure Rust).
//! - `map`: the whole-track `TrackMap` the planner works from.
//! - `structure`: bars, phrases, endings and openings from a map.
//! - `plan`: candidates × recipes, costed from predicted scorecard terms.
//! - `render`: plays a `TransitionScript` (with `stretch`, `dsp`, `align`).
//! - `score`: the scorecard of a rendered transition.
//! - `vocal`: vocal activity per frame and beat (a small network on `rten`).

pub mod align;
pub mod beats;
pub mod dsp;
pub mod map;
pub mod plan;
pub mod render;
pub mod score;
pub mod signal;
pub mod store;
pub mod stretch;
pub mod structure;
pub mod vocal;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub use beats::{BeatModel, BeatTrack, ModelSize};
pub use map::{BeatUnit, MapAnalyzer, MapError, TrackMap, MAP_VERSION};
pub use store::{clear_map_cache, MapStatus, MapStore};

/// What an AutoMix2 transition did, for the readout and the transition log
/// (`TransitionReport::automix2`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Am2Report {
    pub recipe: plan::Recipe,
    /// The intensity the plan was made at.
    pub intensity: plan::Intensity,
    /// Outgoing position where the overlap (or the cut) starts, and the
    /// incoming entry, seconds on each track's own timeline.
    pub exit_s: f64,
    pub entry_s: f64,
    pub overlap_ms: u32,
    pub bars: Option<u32>,
    /// Tempo change of the outgoing track into the overlap, percent.
    pub glide_pct: f64,
    /// The planner's predicted cost (lower is smoother) and its remark.
    pub cost: f64,
    pub why: String,
    /// What the beat alignment did (Phrase Blends).
    pub alignment: Option<String>,
}

use crate::decode::{PcmBuffer, PcmFormat, PcmSink, StreamInfo};

/// Decode `path` as playback would: a TIDAL cache entry (`.fmp4`) through the
/// stream decoder, anything else through the local-file path (gapless,
/// symphonia's probe). For the lab and the map analysers.
pub fn decode_path(path: &Path, sink: &mut dyn PcmSink) -> crate::Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "fmp4" {
        let file = std::fs::File::open(path)
            .map_err(|e| crate::Error::File(format!("{}: {e}", path.display())))?;
        crate::decode::run(file, "mp4", sink)
    } else {
        crate::local::open(path, None, |_| {})?.decode(sink)
    }
}

/// Feeds decoded buffers to a `MapAnalyzer`; stops on a cancel.
struct MapSink<'a> {
    analyzer: Option<MapAnalyzer>,
    cancel: &'a AtomicBool,
    failed: Option<MapError>,
}

impl PcmSink for MapSink<'_> {
    fn preferred_format(&self) -> PcmFormat {
        PcmFormat::F32
    }

    fn on_stream_info(&mut self, info: &StreamInfo) -> crate::Result<()> {
        match MapAnalyzer::new(info.sample_rate, info.channels as usize) {
            Ok(a) => {
                self.analyzer = Some(a);
                Ok(())
            }
            Err(e) => {
                self.failed = Some(e);
                Err(crate::Error::Decode("invalid sample format".into()))
            }
        }
    }

    fn on_samples(&mut self, buf: PcmBuffer) -> crate::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            self.failed = Some(MapError::Cancelled);
            return Err(crate::Error::Decode("mapping cancelled".into()));
        }
        if let Some(a) = self.analyzer.as_mut() {
            a.push_pcm(&buf);
        }
        Ok(())
    }
}

/// Decode a file into a `MapAnalyzer`.
fn decode_for_map(path: &Path, cancel: &AtomicBool) -> Result<MapAnalyzer, MapError> {
    let mut sink = MapSink {
        analyzer: None,
        cancel,
        failed: None,
    };
    let decoded = decode_path(path, &mut sink);
    if let Some(e) = sink.failed {
        return Err(e);
    }
    decoded.map_err(MapError::File)?;
    sink.analyzer
        .ok_or_else(|| MapError::File(crate::Error::File(format!("{}: no audio", path.display()))))
}

/// Map a file (local, or a TIDAL cache entry). Blocking; run it on a thread
/// of its own.
pub fn analyze_path(
    path: &Path,
    model: &mut BeatModel,
    cancel: &AtomicBool,
) -> Result<TrackMap, MapError> {
    decode_for_map(path, cancel)?.finish(model)
}

/// A file as the maps hear it: analysis-rate mono, its rate, and the
/// track's length in seconds (the lab's vocal features).
pub fn decode_mono(path: &Path) -> Result<(Vec<f32>, u32, f64), MapError> {
    Ok(decode_for_map(path, &AtomicBool::new(false))?.into_mono())
}
