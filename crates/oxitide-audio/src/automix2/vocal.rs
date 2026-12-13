//! Vocal activity for the maps (plan C3): the probability that a voice sings,
//! per 20 ms frame and then per beat, from a small convolutional network on
//! log-mel frames, run on `rten` (pure Rust).
//!
//! The network learned from HTDemucs (Rouard, Massa, Défossez 2023): its
//! labels are the level of HTDemucs's vocal stem against the mix
//! (`scripts/automix2/vocal_teacher.py`, `train_vocal.py`). The features are
//! computed here only, for training (the lab's `vfeatures`) as in use, so the
//! two cannot drift apart.

use std::f64::consts::PI;

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

/// Feature frames per second: frame `k` is centred on `k / FPS` seconds.
pub const FPS: f64 = 50.0;
/// Mel bands, `F_LO..F_HI` Hz.
pub const MEL: usize = 64;
const F_LO: f64 = 80.0;
const F_HI: f64 = 8_000.0;
/// The level reference: this percentile of the frames' total mel level, so
/// the features do not depend on how loud the track is mastered.
const REF_PERCENTILE: f64 = 0.95;
/// The reference at least (levels are of the unnormalised FFT: a full-scale
/// sine reads about +48 dB, a quiet master's loud frames +20 dB or more).
const MIN_REFERENCE_DB: f32 = -40.0;
/// A feature is `(max(level − reference, FLOOR_DB) − OFFSET_DB) / SCALE_DB`.
const FLOOR_DB: f32 = -80.0;
const OFFSET_DB: f32 = -40.0;
const SCALE_DB: f32 = 20.0;
/// The network runs on chunks of this many frames, with `CONTEXT` frames of
/// real audio either side (more than its receptive field) so a chunk's edges
/// read as they would in one pass.
const CHUNK: usize = 1500;
const CONTEXT: usize = 64;

/// Log-mel frames of a track: `frames × MEL`, frame-major.
#[derive(Debug, Clone, PartialEq)]
pub struct VocalFeatures {
    pub frames: usize,
    pub data: Vec<f32>,
}

impl VocalFeatures {
    pub fn frame(&self, k: usize) -> &[f32] {
        &self.data[k * MEL..(k + 1) * MEL]
    }
}

/// The FFT size at `rate`: the largest power of two within 50 ms (1024 at
/// 22.05 and 24 kHz).
fn fft_size(rate: f64) -> usize {
    let n = ((rate * 0.05) as usize).max(64);
    1 << (usize::BITS - 1 - n.leading_zeros())
}

fn hz_to_mel(f: f64) -> f64 {
    2595.0 * (1.0 + f / 700.0).log10()
}

fn mel_to_hz(m: f64) -> f64 {
    700.0 * (10f64.powf(m / 2595.0) - 1.0)
}

/// Triangular (HTK) mel filters over the bins of an `n`-point FFT at `rate`.
fn mel_filters(n: usize, rate: f64) -> Vec<Vec<(usize, f32)>> {
    let bins = n / 2 + 1;
    let hi = F_HI.min(rate / 2.0 * 0.98);
    let (m_lo, m_hi) = (hz_to_mel(F_LO), hz_to_mel(hi));
    let points: Vec<f64> = (0..MEL + 2)
        .map(|i| mel_to_hz(m_lo + (m_hi - m_lo) * i as f64 / (MEL + 1) as f64))
        .collect();
    (0..MEL)
        .map(|m| {
            let (f0, f1, f2) = (points[m], points[m + 1], points[m + 2]);
            let filt: Vec<(usize, f32)> = (0..bins)
                .filter_map(|k| {
                    let f = k as f64 * rate / n as f64;
                    let w = if f > f0 && f <= f1 {
                        (f - f0) / (f1 - f0)
                    } else if f > f1 && f < f2 {
                        (f2 - f) / (f2 - f1)
                    } else {
                        0.0
                    };
                    (w > 0.0).then_some((k, w as f32))
                })
                .collect();
            if filt.is_empty() {
                // A band narrower than a bin (low bands at small FFT sizes):
                // the nearest bin.
                let k = ((f1 * n as f64 / rate).round() as usize).min(bins - 1);
                vec![(k, 1.0)]
            } else {
                filt
            }
        })
        .collect()
}

/// The vocal model's input for mono `samples` at `rate` (the maps' analysis
/// rate). Frame `k` is centred on sample `k · rate / FPS`.
pub fn features(samples: &[f32], rate: f64) -> VocalFeatures {
    let hop = (rate / FPS).round().max(1.0) as usize;
    if samples.is_empty() {
        return VocalFeatures {
            frames: 0,
            data: Vec::new(),
        };
    }
    let frames = samples.len() / hop + 1;
    let n = fft_size(rate);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(n);
    let window: Vec<f32> = (0..n)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32)
        .collect();
    let filters = mel_filters(n, rate);
    let mut buf = vec![Complex::<f32>::default(); n];
    let mut scratch = vec![Complex::<f32>::default(); fft.get_inplace_scratch_len()];
    let mut power = vec![0f32; n / 2 + 1];
    let mut levels = vec![0f32; frames * MEL];
    let mut totals = Vec::with_capacity(frames);
    for k in 0..frames {
        let start = (k * hop) as isize - (n / 2) as isize;
        for (i, slot) in buf.iter_mut().enumerate() {
            let j = start + i as isize;
            let s = if j >= 0 && (j as usize) < samples.len() {
                samples[j as usize]
            } else {
                0.0
            };
            *slot = Complex::new(s * window[i], 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        for (p, c) in power.iter_mut().zip(&buf) {
            *p = c.norm_sqr();
        }
        let mut total = 0f64;
        for (m, filt) in filters.iter().enumerate() {
            let e: f64 = filt.iter().map(|&(b, w)| (power[b] * w) as f64).sum();
            total += e;
            levels[k * MEL + m] = (10.0 * (e + 1e-12).log10()) as f32;
        }
        totals.push(10.0 * (total + 1e-12).log10());
    }
    let mut sorted = totals.clone();
    sorted.sort_by(f64::total_cmp);
    // Never below `MIN_REFERENCE_DB`, so digital silence stays silence.
    let reference = (sorted[((sorted.len() - 1) as f64 * REF_PERCENTILE).round() as usize] as f32)
        .max(MIN_REFERENCE_DB);
    for v in &mut levels {
        *v = ((*v - reference).max(FLOOR_DB) - OFFSET_DB) / SCALE_DB;
    }
    VocalFeatures {
        frames,
        data: levels,
    }
}

/// The network built into the app (`scripts/automix2/train_vocal.py`; about
/// 70k parameters).
static NETWORK: &[u8] = include_bytes!("vocal.onnx");
/// Whether `NETWORK` is the trained network. While false it is a stand-in
/// with the same layers (for the runtime test), and maps say their vocals
/// are unknown.
const TRAINED: bool = false;

/// The network (ONNX), on rten.
pub struct VocalModel {
    model: rten::Model,
}

impl VocalModel {
    /// The network built into the app (an error until it is trained).
    pub fn embedded() -> Result<Self, String> {
        if !TRAINED {
            return Err("the vocal network is not trained yet".into());
        }
        Self::from_static(NETWORK)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        rten::Model::load(bytes)
            .map(|model| Self { model })
            .map_err(|e| format!("loading the vocal model: {e}"))
    }

    pub fn from_static(bytes: &'static [u8]) -> Result<Self, String> {
        rten::Model::load_static_slice(bytes)
            .map(|model| Self { model })
            .map_err(|e| format!("loading the vocal model: {e}"))
    }

    /// Vocal probability per feature frame.
    pub fn frame_probs(&self, feats: &VocalFeatures) -> Result<Vec<f32>, String> {
        self.chunked_probs(feats, CHUNK, CONTEXT)
    }

    fn chunked_probs(
        &self,
        feats: &VocalFeatures,
        chunk: usize,
        context: usize,
    ) -> Result<Vec<f32>, String> {
        let t = feats.frames;
        let mut out = Vec::with_capacity(t);
        let mut start = 0;
        while start < t {
            let end = (start + chunk).min(t);
            let lo = start.saturating_sub(context);
            let hi = (end + context).min(t);
            let logits = self.run(feats, lo, hi)?;
            out.extend(
                logits[start - lo..end - lo]
                    .iter()
                    .map(|&x| 1.0 / (1.0 + (-x).exp())),
            );
            start = end;
        }
        Ok(out)
    }

    /// Logits of frames `lo..hi`: the network reads `[1, 1, MEL, frames]`.
    fn run(&self, feats: &VocalFeatures, lo: usize, hi: usize) -> Result<Vec<f32>, String> {
        let n = hi - lo;
        let mut input = vec![0f32; MEL * n];
        for k in 0..n {
            for (m, &v) in feats.frame(lo + k).iter().enumerate() {
                input[m * n + k] = v;
            }
        }
        let view = rten::ValueView::from_shape(&[1, 1, MEL, n][..], &input[..])
            .map_err(|e| format!("vocal model input: {e}"))?;
        let output = self
            .model
            .run_one(view.into(), None)
            .map_err(|e| format!("vocal model: {e}"))?;
        let logits = output
            .into_tensor::<f32>()
            .ok_or_else(|| "vocal model: output is not f32".to_string())?
            .into_data();
        if logits.len() != n {
            return Err(format!(
                "vocal model: {} outputs for {n} frames",
                logits.len()
            ));
        }
        Ok(logits)
    }
}

/// A deck counts fully as heard within this many dB of the other deck, and
/// not at all 10 dB further under it.
const HEARD_DB: f64 = 6.0;

/// Each deck's vocal activity as heard in a rendered transition, one value
/// per `score::CURVE_STEP_S` from the render's start (`ScoreInput::vocals`):
/// the network's probability on the deck's own audio (as rendered: faded,
/// filtered, stretched), times how audible the deck is against the other.
/// Decks are interleaved `channels` at `rate`.
pub fn heard(
    model: &VocalModel,
    out_deck: &[f32],
    in_deck: &[f32],
    channels: usize,
    rate: u32,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let step = super::score::CURVE_STEP_S;
    let ch = channels.max(1);
    let frames = out_deck.len().min(in_deck.len()) / ch;
    let steps = (frames as f64 / rate as f64 / step) as usize;
    let probs = |deck: &[f32]| -> Result<Vec<f32>, String> {
        let (mono, arate) = super::score::mono_at_analysis_rate(deck, ch, rate);
        model.frame_probs(&features(&mono, arate))
    };
    let level_db = |deck: &[f32], k: usize| -> f64 {
        let a = ((k as f64 * step * rate as f64) as usize * ch).min(deck.len());
        let b = (((k + 1) as f64 * step * rate as f64) as usize * ch).min(deck.len());
        let ms =
            deck[a..b].iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / (b - a).max(1) as f64;
        10.0 * (ms + 1e-12).log10()
    };
    let audible = |rel_db: f64| ((rel_db + HEARD_DB + 10.0) / 10.0).clamp(0.0, 1.0) as f32;
    let (pa, pb) = (probs(out_deck)?, probs(in_deck)?);
    let (mut a, mut b) = (Vec::with_capacity(steps), Vec::with_capacity(steps));
    for k in 0..steps {
        let (la, lb) = (level_db(out_deck, k), level_db(in_deck, k));
        let t = k as f64 * step;
        a.push(mean_over(&pa, t, step) * audible(la - lb));
        b.push(mean_over(&pb, t, step) * audible(lb - la));
    }
    Ok((a, b))
}

/// The mean of `probs` (one per frame) over the frames centred in
/// `[t, t + dur)`; the nearest frame when none is.
pub fn mean_over(probs: &[f32], t: f64, dur: f64) -> f32 {
    if probs.is_empty() {
        return 0.0;
    }
    let last = probs.len() - 1;
    // First frame at or after a time (a hair of tolerance for times that
    // land on a frame in decimal but not in binary).
    let first_from = |s: f64| (s * FPS - 1e-6).ceil().max(0.0) as usize;
    let a = first_from(t).min(last);
    let b = first_from(t + dur).min(probs.len());
    if b > a {
        probs[a..b].iter().sum::<f32>() / (b - a) as f32
    } else {
        probs[((t * FPS).round().max(0.0) as usize).min(last)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f64, secs: f64, amp: f32) -> Vec<f32> {
        (0..(rate * secs) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                // A sung-like harmonic tone with vibrato.
                let f0 = 220.0 * (1.0 + 0.02 * (2.0 * PI * 5.5 * t).sin());
                (1..=8)
                    .map(|h| (2.0 * PI * f0 * h as f64 * t).sin() / h as f64)
                    .sum::<f64>() as f32
                    * amp
            })
            .collect()
    }

    #[test]
    fn features_are_framed_at_fifty_per_second_and_do_not_depend_on_level() {
        for rate in [22_050.0, 24_000.0] {
            let loud = tone(rate, 3.0, 0.5);
            let quiet: Vec<f32> = loud.iter().map(|s| s * 0.05).collect();
            let a = features(&loud, rate);
            let b = features(&quiet, rate);
            assert_eq!(a.frames, 151, "{rate}");
            assert_eq!(a.data.len(), a.frames * MEL);
            assert!(a.data.iter().all(|v| v.is_finite()));
            let worst = a
                .data
                .iter()
                .zip(&b.data)
                .map(|(x, y)| (x - y).abs())
                .fold(0f32, f32::max);
            assert!(worst < 1e-3, "{rate}: {worst}");
            // The tone's bands stand out from the empty ones.
            let mid = a.frame(75);
            let max = mid.iter().copied().fold(f32::MIN, f32::max);
            let min = mid.iter().copied().fold(f32::MAX, f32::min);
            assert!(max - min > 2.0, "{rate}: {min}..{max}");
        }
    }

    #[test]
    fn silence_reads_as_the_floor() {
        let f = features(&vec![0.0; 22_050], 22_050.0);
        let floor = (FLOOR_DB - OFFSET_DB) / SCALE_DB;
        assert!(f.data.iter().all(|&v| (v - floor).abs() < 1e-6));
    }

    /// The fixed input `train_vocal.py` writes its reference logits for.
    fn reference_input(frames: usize) -> VocalFeatures {
        let mut data = vec![0f32; frames * MEL];
        for f in 0..frames {
            for m in 0..MEL {
                data[f * MEL + m] = ((0.37 * m as f64 + 0.11 * f as f64).sin()
                    * (0.05 * f as f64).cos()
                    * 1.5) as f32;
            }
        }
        VocalFeatures { frames, data }
    }

    #[test]
    fn rten_reads_the_network_as_pytorch_does_and_chunks_change_nothing() {
        #[derive(serde::Deserialize)]
        struct Reference {
            frames: usize,
            logits: Vec<f32>,
        }
        let r: Reference = serde_json::from_str(include_str!("vocal_reference.json")).unwrap();
        let feats = reference_input(r.frames);
        let model = VocalModel::from_static(NETWORK).unwrap();
        let logits = model.run(&feats, 0, r.frames).unwrap();
        let worst = logits
            .iter()
            .zip(&r.logits)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert!(worst < 2e-3, "rten vs PyTorch: {worst}");
        // Chunks with context (more than the receptive field) read as one pass.
        let whole = model.chunked_probs(&feats, r.frames, 0).unwrap();
        let chunked = model.chunked_probs(&feats, 37, 48).unwrap();
        let worst = whole
            .iter()
            .zip(&chunked)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert_eq!(chunked.len(), r.frames);
        assert!(worst < 1e-4, "chunked vs whole: {worst}");
    }

    #[test]
    fn a_deck_that_cannot_be_heard_has_no_vocals() {
        let rate = 44_100;
        let tone: Vec<f32> = tone(rate as f64, 2.0, 0.5)
            .into_iter()
            .flat_map(|s| [s, s])
            .collect();
        let quiet: Vec<f32> = tone.iter().map(|s| s * 0.001).collect(); // −60 dB
        let model = VocalModel::from_static(NETWORK).unwrap();
        let (a, b) = heard(&model, &tone, &quiet, 2, rate).unwrap();
        assert_eq!(a.len(), 20);
        assert_eq!(b.len(), 20);
        assert!(b.iter().all(|&v| v == 0.0), "{b:?}");
        assert!(a.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn a_beat_takes_the_mean_of_its_frames() {
        // 50 fps: frames 0..10 are 0, 10..20 are 1.
        let probs: Vec<f32> = (0..20).map(|k| if k < 10 { 0.0 } else { 1.0 }).collect();
        assert_eq!(mean_over(&probs, 0.0, 0.2), 0.0);
        assert_eq!(mean_over(&probs, 0.2, 0.2), 1.0);
        assert!((mean_over(&probs, 0.1, 0.2) - 0.5).abs() < 1e-6);
        // Shorter than a frame: the nearest one; past the end: the last.
        assert_eq!(mean_over(&probs, 0.301, 0.001), 1.0);
        assert_eq!(mean_over(&probs, 5.0, 0.5), 1.0);
    }
}
