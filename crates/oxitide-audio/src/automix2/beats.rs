//! Beats and downbeats from Beat This! (Foscarin, Schlüter, Widmer, ISMIR 2024)
//! through the `beat-this` crate on `rten`, pure Rust (AM2-D4).
//!
//! The models are ONNX files (MIT, converted from the official checkpoints):
//! `mel_spectrogram.onnx` plus `beat_this_small.onnx` or `beat_this.onnx`.
//! `scripts/automix2/fetch-models.mjs` downloads them.

use std::path::Path;

use beat_this::{BeatThis, RtenRuntime, Runtime};

use super::vocal::VocalModel;

type RtenModel = <RtenRuntime as Runtime>::Model;

/// The beat model's logit frame rate.
pub const LOGIT_FPS: f64 = 50.0;
/// A downbeat this close to a beat marks that beat.
const DOWNBEAT_SNAP_S: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSize {
    /// `beat_this_small.onnx` (~10 MB).
    Small,
    /// `beat_this.onnx` (~83 MB).
    Full,
}

impl ModelSize {
    pub fn file_name(self) -> &'static str {
        match self {
            ModelSize::Small => "beat_this_small.onnx",
            ModelSize::Full => "beat_this.onnx",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ModelSize::Small => "beat_this_small",
            ModelSize::Full => "beat_this",
        }
    }
}

/// A loaded Beat This! pipeline, with the vocal network beside it (the maps'
/// two models). Not cheap to load (the full model is ~83 MB); load once and
/// reuse. `Send`, so it can live on a worker thread.
pub struct BeatModel {
    inner: BeatThis<RtenModel>,
    pub size: ModelSize,
    /// None when the built-in network failed to load: maps then say their
    /// vocals are unknown.
    vocal: Option<VocalModel>,
}

/// Beats of a track, with a downbeat flag and confidences per beat.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatTrack {
    /// Beat times, seconds, ascending.
    pub beats: Vec<f64>,
    pub downbeat: Vec<bool>,
    /// σ(beat logit) at the beat (the largest within ±1 frame), 0..1.
    pub beat_conf: Vec<f32>,
    /// σ(downbeat logit) at the beat, 0..1.
    pub downbeat_conf: Vec<f32>,
}

impl BeatModel {
    /// Load `mel_spectrogram.onnx` and the chosen beat model from `dir`.
    pub fn load(dir: &Path, size: ModelSize) -> Result<Self, String> {
        let mel = dir.join("mel_spectrogram.onnx");
        let beat = dir.join(size.file_name());
        let inner = BeatThis::new(&RtenRuntime, &mel, &beat)
            .map_err(|e| format!("loading Beat This! from {}: {e}", dir.display()))?;
        let vocal = VocalModel::embedded()
            .map_err(|e| tracing::warn!("AutoMix2 maps without vocals: {e}"))
            .ok();
        Ok(Self { inner, size, vocal })
    }

    /// The vocal network's probability per frame (`vocal::FPS`) for mono
    /// `samples` at the maps' analysis `rate`; None when it cannot run.
    pub fn vocal_probs(&self, samples: &[f32], rate: u32) -> Option<Vec<f32>> {
        let model = self.vocal.as_ref()?;
        model
            .frame_probs(&super::vocal::features(samples, rate as f64))
            .map_err(|e| tracing::warn!("AutoMix2 vocal network: {e}"))
            .ok()
    }

    /// Track beats in mono `samples` at `rate` (resampled to 22.05 kHz
    /// inside the pipeline).
    pub fn track(&mut self, samples: &[f32], rate: u32) -> Result<BeatTrack, String> {
        let analysis = self
            .inner
            .analyze_audio(samples, rate)
            .map_err(|e| format!("beat tracking: {e}"))?;
        Ok(beat_track(
            &analysis.beats,
            &analysis.downbeats,
            &analysis.beat_logits,
            &analysis.downbeat_logits,
        ))
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// The largest logit within ±1 frame of `t`, as a probability.
fn conf_at(logits: &[f32], t: f64) -> f32 {
    if logits.is_empty() {
        return 0.0;
    }
    let f = (t * LOGIT_FPS).round() as isize;
    let lo = (f - 1).max(0) as usize;
    let hi = ((f + 1).max(0) as usize).min(logits.len() - 1);
    if lo > hi {
        return 0.0;
    }
    let best = logits[lo..=hi]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    sigmoid(best)
}

/// The pipeline reports beats on whole 20 ms frames (±4 % of a 125 BPM beat,
/// enough to flam a beat-matched overlap). Move `t` to the vertex of the
/// parabola through the logits around its frame, when that frame is a peak.
fn refine(t: f64, logits: &[f32]) -> f64 {
    let f = (t * LOGIT_FPS).round() as isize;
    if f <= 0 || (f as usize) + 1 >= logits.len() {
        return t;
    }
    let f = f as usize;
    let (a, b, c) = (logits[f - 1], logits[f], logits[f + 1]);
    if b < a || b < c {
        return t;
    }
    let denom = a - 2.0 * b + c;
    if denom.abs() < 1e-6 {
        return t;
    }
    let delta = (0.5 * (a - c) / denom).clamp(-0.5, 0.5);
    (f as f64 + delta as f64) / LOGIT_FPS
}

/// Assemble a `BeatTrack` from the pipeline's outputs.
pub(crate) fn beat_track(
    beats: &[f32],
    downbeats: &[f32],
    beat_logits: &[f32],
    downbeat_logits: &[f32],
) -> BeatTrack {
    let mut beats: Vec<f64> = beats
        .iter()
        .map(|&b| refine(b as f64, beat_logits))
        .collect();
    // Refinement never reorders beats ≥ 2 frames apart, but keep it strict.
    beats.dedup_by(|b, a| *b <= *a);
    let mut downbeat = vec![false; beats.len()];
    for &d in downbeats {
        let d = d as f64;
        // Nearest beat (beats are sorted).
        let i = beats.partition_point(|&b| b < d);
        let best = [i.wrapping_sub(1), i]
            .into_iter()
            .filter(|&j| j < beats.len())
            .min_by(|&a, &b| (beats[a] - d).abs().total_cmp(&(beats[b] - d).abs()));
        if let Some(j) = best {
            if (beats[j] - d).abs() <= DOWNBEAT_SNAP_S {
                downbeat[j] = true;
            }
        }
    }
    let beat_conf = beats.iter().map(|&t| conf_at(beat_logits, t)).collect();
    let downbeat_conf = beats.iter().map(|&t| conf_at(downbeat_logits, t)).collect();
    BeatTrack {
        beats,
        downbeat,
        beat_conf,
        downbeat_conf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downbeats_snap_to_the_nearest_beat_and_confidence_reads_the_logits() {
        let beats = [0.5f32, 1.0, 1.5, 2.0, 2.5];
        let downbeats = [0.51f32, 2.49];
        // 50 fps logits: high at beats, low elsewhere.
        let mut beat_logits = vec![-6.0f32; 150];
        for &b in &beats {
            beat_logits[(b as f64 * LOGIT_FPS).round() as usize] = 4.0;
        }
        let downbeat_logits = vec![-6.0f32; 150];
        let t = beat_track(&beats, &downbeats, &beat_logits, &downbeat_logits);
        assert_eq!(t.downbeat, vec![true, false, false, false, true]);
        assert!(t.beat_conf.iter().all(|&c| c > 0.95));
        assert!(t.downbeat_conf.iter().all(|&c| c < 0.01));
    }

    #[test]
    fn beats_are_refined_between_frames() {
        // A logit parabola peaking at frame 25.3 (t = 0.506 s).
        let logits: Vec<f32> = (0..60)
            .map(|f| 4.0 - 0.5 * (f as f32 - 25.3).powi(2))
            .collect();
        let t = beat_track(&[0.5], &[], &logits, &vec![-6.0; 60]);
        assert!((t.beats[0] - 0.506).abs() < 1e-4, "{}", t.beats[0]);
    }
}
