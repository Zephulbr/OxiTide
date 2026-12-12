//! AutoMix analysis (Track 7b): silence bounds, beat grids, and transition
//! planning. Pure functions over in-memory audio — the engine supplies the
//! held-back tail of the outgoing track and a pre-read head of the next one.

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use serde::{Deserialize, Serialize};

use crate::analysis::{
    EndMeasures, EndSummary, LevelCurve, StartMeasures, StartSummary, StoredGrid,
    EDGE_GAIN_SPAN_DB, SUMMARY_WINDOW_S,
};
use crate::decode::PcmBuffer;
use crate::dsp::{extend_normalized, CrossfadeSettings, GainRide, MixShape, Tail, TransitionStyle};

/// Short-term level analysis: block length and smoothing half-width (blocks).
pub(crate) const LEVEL_BLOCK_S: f64 = 0.05;
const LEVEL_SMOOTH: usize = 4;
/// The outgoing fade has started once the level stays this far under the body.
const FADE_DB: f64 = 4.0;
/// The outgoing track has died down once it stays this far under the body.
const QUIET_DB: f64 = 18.0;
/// An opening is "in" (or "cold" from its first 150 ms) this close to its body.
const ENTRY_DB: f64 = 6.0;
/// Quick (AM-D17, owner 2026-10-13: "too abrupt, too close"): overlaps run at
/// most `QUICK_MAX_S` after a decay, `QUICK_HARD_S` at a hard stop; the
/// incoming track fades in over `QUICK_ATTACK_S`, or `QUICK_COLD_ATTACK_S`
/// when it opens loud.
const QUICK_MAX_S: f64 = 3.0;
const QUICK_HARD_S: f64 = 1.5;
const QUICK_ATTACK_S: f64 = 1.0;
const QUICK_COLD_ATTACK_S: f64 = 0.2;
/// An ending that declines for less than this before its audible end is a
/// hard stop.
const HARD_STOP_S: f64 = 0.75;
/// Auto (AM-D18): silence under this at both edges, with a hard stop into a
/// loud opening, is a continuous recording (live album, mix) and plays
/// gapless; a fade-out this long is cut by Blend; an intro this long rises
/// under a hard stop (Classic).
const CONTINUOUS_GAP_S: f64 = 0.15;
const LONG_FADE_S: f64 = 6.0;
const SLOW_INTRO_S: f64 = 2.0;
/// Most audible ending a blend cuts, and most intro (beyond silence) it skips.
const MAX_CUT_OUT_S: f64 = 12.0;
const MAX_CUT_IN_S: f64 = 8.0;
/// Width of the bass swap at the centre of a blend.
const SWAP_S: f64 = 0.25;
/// An ending that drops under the body but then holds (slope above this, in
/// dB/s, for at least `SPARSE_MIN_S`) is sparse — a vocal or a lone
/// instrument left over — not a fade, so a blend keeps it (AM-D15).
const SPARSE_SLOPE_DB_S: f64 = -1.5;
const SPARSE_MIN_S: f64 = 2.0;
/// Blend's level ride (AM-D14): the incoming track enters at most this far
/// under its own level, and is back at unity this long after the overlap.
const RIDE_MAX_DB: f64 = 6.0;
const RIDE_RECOVER_S: f64 = 4.0;
/// Outgoing tail held back beyond the crossfade, and incoming opening
/// pre-read, whenever AutoMix is on: enough for any style to be planned (and
/// replayed) from one transition.
const AUTOMIX_HOLD_MS: u32 = 14_000;
pub(crate) const AUTOMIX_HEAD_S: f64 = 20.0;
/// Audio kept around the overlap in a replay.
const REPLAY_CONTEXT_S: f64 = 6.0;

/// Peak level below which audio counts as silence (−54 dBFS).
pub(crate) const SILENCE_THRESHOLD: f64 = 0.001_995;
/// Longest leading silence trimmed from an incoming track, so quiet intros
/// (orchestral, shoegaze swells) are not eaten.
pub const MAX_LEAD_TRIM_S: f64 = 4.0;
/// Analysis runs at roughly this rate after box decimation.
pub(crate) const ANALYSIS_RATE: f64 = 11_025.0;
pub(crate) const FFT_SIZE: usize = 512;
pub(crate) const HOP: usize = 64;
pub(crate) const MIN_BPM: f64 = 60.0;
pub(crate) const MAX_BPM: f64 = 200.0;
const PRIOR_BPM: f64 = 120.0;
/// Log-Gaussian tempo prior width, in octaves.
const PRIOR_OCTAVES: f64 = 1.0;
/// Dynamic-programming penalty on deviating from the period.
const TIGHTNESS: f64 = 100.0;
/// Grids below this confidence never drive a beat-matched transition.
pub const CONFIDENCE_FLOOR: f64 = 0.35;
/// Largest relative period difference beat matching accepts without stretching.
const MAX_TEMPO_DIFF: f64 = 0.04;
/// Largest beat misalignment tolerated at either end of the overlap.
const MAX_DRIFT_S: f64 = 0.030;

/// Interleaved, normalized audio in memory.
#[derive(Debug, Clone, Copy)]
pub struct Clip<'a> {
    pub samples: &'a [f64],
    pub channels: usize,
    pub rate: u32,
}

impl<'a> Clip<'a> {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// The frames in `[start, end)`.
    fn slice(&self, start: usize, end: usize) -> Clip<'a> {
        let ch = self.channels.max(1);
        let end = end.min(self.frames());
        let start = start.min(end);
        Clip {
            samples: &self.samples[start * ch..end * ch],
            channels: ch,
            rate: self.rate,
        }
    }
}

/// First audible frame and one past the last, or `None` for a silent clip.
pub fn audible_bounds(clip: &Clip) -> Option<(usize, usize)> {
    let ch = clip.channels.max(1);
    let loud = |frame: &[f64]| frame.iter().any(|s| s.abs() > SILENCE_THRESHOLD);
    let start = clip.samples.chunks(ch).position(loud)?;
    let end = clip.samples.chunks(ch).rposition(loud)? + 1;
    Some((start, end))
}

/// Short-term level in dB per `block` frames: `smooth` averages power over
/// ±200 ms, `raw` is the block alone.
struct Levels {
    smooth: Vec<f64>,
    raw: Vec<f64>,
    block: usize,
}

fn levels(clip: &Clip) -> Levels {
    let ch = clip.channels.max(1);
    let block = level_block(clip.rate);
    let power: Vec<f64> = clip
        .samples
        .chunks(block * ch)
        .map(|c| c.iter().map(|s| s * s).sum::<f64>() / c.len() as f64)
        .collect();
    levels_from_power(&power, block)
}

/// Frames in one level block at `rate`.
pub(crate) fn level_block(rate: u32) -> usize {
    ((rate as f64 * LEVEL_BLOCK_S) as usize).max(1)
}

/// `Levels` from each block's mean power (all channels).
fn levels_from_power(power: &[f64], block: usize) -> Levels {
    let db = |p: f64| 10.0 * p.max(1e-12).log10();
    let smooth = (0..power.len())
        .map(|i| {
            let lo = i.saturating_sub(LEVEL_SMOOTH);
            let hi = (i + LEVEL_SMOOTH + 1).min(power.len());
            db(power[lo..hi].iter().sum::<f64>() / (hi - lo) as f64)
        })
        .collect();
    Levels {
        smooth,
        raw: power.iter().map(|&p| db(p)).collect(),
        block,
    }
}

fn percentile(values: &[f64], q: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// How an outgoing track ends, in frames of its (audible) tail.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ending {
    /// Where its level starts to stay `FADE_DB` under the body (a fade-out or
    /// the final chord's decay); the tail's end when it never drops.
    fade_start: usize,
    /// Where it stays `QUIET_DB` under the body: the track has died down.
    quiet: usize,
    /// The drop after `fade_start` holds instead of falling: a sparse ending
    /// (vocals or one instrument left), not a fade-out.
    sparse: bool,
    /// Body level, dB (75th percentile of the short-term level).
    body_db: f64,
}

/// What kind of ending a track has (AM-D18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndingKind {
    /// Full level up to the end (under `HARD_STOP_S` of decline).
    HardStop,
    /// A short decay: a final chord or hit ringing out.
    RingOut,
    /// A steady decline of at least `FADE_OUT_MIN_S`.
    FadeOut,
    /// The level drops and holds: vocals or one instrument left.
    Sparse,
}

/// A decline this long is a fade-out rather than a ring-out.
const FADE_OUT_MIN_S: f64 = 4.0;

impl Ending {
    /// `audible_end` is the end of the clip this ending was measured on.
    fn kind(&self, audible_end: usize, rate: u32) -> EndingKind {
        let decline = audible_end.saturating_sub(self.fade_start);
        if self.sparse {
            EndingKind::Sparse
        } else if decline < frames_at(HARD_STOP_S, rate) {
            EndingKind::HardStop
        } else if decline >= frames_at(FADE_OUT_MIN_S, rate) {
            EndingKind::FadeOut
        } else {
            EndingKind::RingOut
        }
    }
}

/// What the planner measured about a pair (AM-D18). Auto picks a style from
/// it, and every AutoMix transition logs it so the rules can be checked by ear.
/// Levels include ReplayGain.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionFeatures {
    pub ending: EndingKind,
    /// From the fade point to the audible end.
    pub decline_s: f64,
    pub trailing_silence_s: f64,
    pub lead_silence_s: f64,
    /// The next track is loud from its first 150 ms.
    pub cold_open: bool,
    /// Until the next track reaches its body (after its lead silence).
    pub intro_s: f64,
    pub out_body_db: f64,
    pub in_body_db: f64,
}

/// Measure the pair; `None` without a pre-read head or with too little audio.
pub fn features(tail: &Clip, head: Option<&Clip>) -> Option<TransitionFeatures> {
    let head = head.map(|h| In::live(*h));
    features_of(&Out::live(*tail), head.as_ref())
}

fn features_of(out: &Out, inn: Option<&In>) -> Option<TransitionFeatures> {
    let inn = inn?;
    let (audible_end, lead) = edges(out, Some(inn), true);
    let e = out.ending(audible_end)?;
    let o = inn.opening(lead)?;
    let secs = |frames: usize, rate: u32| frames as f64 / rate.max(1) as f64;
    let (tail_rate, head_rate) = (out.clip.rate, inn.clip.rate);
    Some(TransitionFeatures {
        ending: e.kind(audible_end, tail_rate),
        decline_s: secs(audible_end - e.fade_start.min(audible_end), tail_rate),
        trailing_silence_s: secs(out.clip.frames() - audible_end, tail_rate),
        lead_silence_s: secs(lead, head_rate),
        cold_open: o.cold,
        intro_s: secs(o.entry, head_rate),
        out_body_db: e.body_db,
        in_body_db: o.body_db,
    })
}

/// Least-squares slope of `values` (one per level block), in dB per second.
fn slope_db_per_s(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let mean_i = (n - 1.0) / 2.0;
    let mean_v = values.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (i, &v) in values.iter().enumerate() {
        num += (i as f64 - mean_i) * (v - mean_v);
        den += (i as f64 - mean_i).powi(2);
    }
    num / den / LEVEL_BLOCK_S
}

fn ending(clip: &Clip) -> Option<Ending> {
    let lv = levels(clip);
    let frames = clip.frames();
    ending_from(&lv, |i| (i * lv.block).min(frames))
}

/// `ending` from a clip's levels; `to_frames(i)` is where block `i` starts
/// in the clip (`i` up to the block count, which is the clip's end).
fn ending_from(lv: &Levels, to_frames: impl Fn(usize) -> usize) -> Option<Ending> {
    let n = lv.smooth.len();
    let per_second = (1.0 / LEVEL_BLOCK_S) as usize;
    if n < 2 * per_second {
        return None;
    }
    // The body is the loud part of the tail away from its last 4 s.
    let body_end = n.saturating_sub(4 * per_second).max(n / 2);
    let body = percentile(&lv.smooth[..body_end], 0.75);
    let stays_under = |drop: f64| {
        let mut i = n;
        while i > 0 && lv.smooth[i - 1] < body - drop {
            i -= 1;
        }
        i
    };
    let (fade, quiet) = (stays_under(FADE_DB), stays_under(QUIET_DB));
    let held = &lv.smooth[fade..quiet.max(fade)];
    let sparse = held.len() as f64 >= SPARSE_MIN_S * per_second as f64
        && slope_db_per_s(held) > SPARSE_SLOPE_DB_S;
    Some(Ending {
        fade_start: to_frames(fade),
        quiet: to_frames(quiet),
        sparse,
        body_db: body,
    })
}

/// Mean level of `clip` in dB (power average).
fn mean_db(clip: &Clip) -> Option<f64> {
    (!clip.samples.is_empty()).then(|| {
        let power = clip.samples.iter().map(|s| s * s).sum::<f64>() / clip.samples.len() as f64;
        10.0 * power.max(1e-12).log10()
    })
}

/// How far under its own level the incoming track should enter so it meets
/// the outgoing track as it plays in the overlap (AM-D14): never a boost, at
/// most `RIDE_MAX_DB`. Both clips carry their ReplayGain already (a stored
/// incoming side adds its gain to its stored level). The overlap's level is
/// always read from the tail audio that is mixed.
fn ride_db(overlap: &Clip, inn: &In, from: usize) -> f64 {
    let Some(out) = mean_db(overlap) else {
        return 0.0;
    };
    let Some(body) = inn.ride_body(from) else {
        return 0.0;
    };
    (out - body).clamp(-RIDE_MAX_DB, 0.0)
}

/// How an incoming track opens, in frames from its first audible sample.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Opening {
    /// First point within `ENTRY_DB` of its body level (end of a slow intro).
    entry: usize,
    /// Loud from its first 150 ms (a hit or a full band at once).
    cold: bool,
    /// Body level, dB (75th percentile of the short-term level).
    body_db: f64,
}

fn opening(clip: &Clip) -> Option<Opening> {
    let lv = levels(clip);
    opening_from(&lv, |i| i * lv.block)
}

/// `opening` from a clip's levels; `to_frames(i)` is where block `i` starts
/// in the clip.
fn opening_from(lv: &Levels, to_frames: impl Fn(usize) -> usize) -> Option<Opening> {
    if lv.smooth.len() < (1.0 / LEVEL_BLOCK_S) as usize {
        return None;
    }
    let body = percentile(&lv.smooth, 0.75);
    let entry = lv.smooth.iter().position(|&l| l >= body - ENTRY_DB)?;
    let cold = lv.raw.iter().take(3).any(|&l| l >= body - ENTRY_DB);
    Some(Opening {
        entry: to_frames(entry),
        cold,
        body_db: body,
    })
}

/// A tempo estimate and beat positions for one clip.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid {
    pub bpm: f64,
    pub period_s: f64,
    /// Beat times in seconds from the clip start, on the fitted grid.
    pub beats_s: Vec<f64>,
    /// Onset strength at each beat, for picking a phase when halving.
    pub strength: Vec<f64>,
    /// 0..1; see `confidence`.
    pub confidence: f64,
}

/// Onset strength envelope on a decimated mono downmix: log-compressed
/// spectral flux in two bands — below ~200 Hz (kick, bass) and full range —
/// each detrended and normalized on its own before summing, so a quiet kick is
/// not drowned by broadband hats and the grid locks to the downbeat side.
pub(crate) struct Envelope {
    pub(crate) values: Vec<f64>,
    /// Envelope samples per second.
    pub(crate) rate: f64,
}

/// Subtract a moving average (±0.25 s), half-wave rectify, and scale to unit
/// standard deviation; `None` when the band is flat.
pub(crate) fn condition(flux: &[f64], rate: f64) -> Option<Vec<f64>> {
    let half = (0.25 * rate).round() as usize;
    let mut prefix = vec![0.0; flux.len() + 1];
    for (i, v) in flux.iter().enumerate() {
        prefix[i + 1] = prefix[i] + v;
    }
    let detrended: Vec<f64> = (0..flux.len())
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(flux.len());
            let mean = (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
            (flux[i] - mean).max(0.0)
        })
        .collect();
    let mean = detrended.iter().sum::<f64>() / detrended.len() as f64;
    let std =
        (detrended.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / detrended.len() as f64).sqrt();
    (std > 1e-9).then(|| detrended.iter().map(|v| v / std).collect())
}

fn onset_envelope(clip: &Clip) -> Option<Envelope> {
    let ch = clip.channels.max(1);
    let factor = ((clip.rate as f64 / ANALYSIS_RATE).floor() as usize).max(1);
    let analysis_rate = clip.rate as f64 / factor as f64;
    let mono: Vec<f64> = clip
        .samples
        .chunks(ch * factor)
        .filter(|block| block.len() == ch * factor)
        .map(|block| block.iter().sum::<f64>() / block.len() as f64)
        .collect();
    if mono.len() < FFT_SIZE * 4 {
        return None;
    }
    let fft = FftPlanner::<f64>::new().plan_fft_forward(FFT_SIZE);
    let window: Vec<f64> = (0..FFT_SIZE)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / FFT_SIZE as f64).cos())
        .collect();
    let bins = FFT_SIZE / 2;
    let low_bins = ((200.0 * FFT_SIZE as f64 / analysis_rate).ceil() as usize).clamp(2, bins);
    let mut previous = vec![0.0f64; bins];
    let mut buffer = vec![Complex::new(0.0, 0.0); FFT_SIZE];
    let frames = (mono.len() - FFT_SIZE) / HOP + 1;
    let mut low = Vec::with_capacity(frames);
    let mut full = Vec::with_capacity(frames);
    for (index, start) in (0..=mono.len() - FFT_SIZE).step_by(HOP).enumerate() {
        for (slot, (sample, w)) in buffer
            .iter_mut()
            .zip(mono[start..start + FFT_SIZE].iter().zip(&window))
        {
            *slot = Complex::new(sample * w, 0.0);
        }
        fft.process(&mut buffer);
        let (mut low_sum, mut full_sum) = (0.0, 0.0);
        for (k, (bin, prev)) in buffer[..bins].iter().zip(previous.iter_mut()).enumerate() {
            let magnitude = (1.0 + 1000.0 * bin.norm()).ln();
            let rise = if index == 0 {
                0.0
            } else {
                (magnitude - *prev).max(0.0)
            };
            *prev = magnitude;
            full_sum += rise;
            if k < low_bins {
                low_sum += rise;
            }
        }
        low.push(low_sum);
        full.push(full_sum);
    }
    envelope_from_flux(&low, &full, analysis_rate / HOP as f64)
}

/// The onset envelope from the two bands' spectral flux, `rate` frames per
/// second.
pub(crate) fn envelope_from_flux(low: &[f64], full: &[f64], rate: f64) -> Option<Envelope> {
    let values: Vec<f64> = match (condition(low, rate), condition(full, rate)) {
        (Some(l), Some(f)) => l.iter().zip(&f).map(|(a, b)| a + b).collect(),
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => return None,
    };
    Some(Envelope { values, rate })
}

/// Best beat period (in envelope samples) from the prior-weighted
/// autocorrelation of the mean-removed envelope, refined to sub-sample
/// precision, plus its periodicity: the unweighted autocorrelation at that lag
/// relative to lag 0 (≈0 for noise, high for a steady beat).
fn estimate_period(env: &Envelope) -> Option<(f64, f64)> {
    let n = env.values.len();
    let min_lag = (env.rate * 60.0 / MAX_BPM).floor().max(2.0) as usize;
    let max_lag = ((env.rate * 60.0 / MIN_BPM).ceil() as usize).min(n / 2);
    if max_lag <= min_lag + 2 {
        return None;
    }
    let mean = env.values.iter().sum::<f64>() / n as f64;
    let centred: Vec<f64> = env.values.iter().map(|v| v - mean).collect();
    let acf = |lag: usize| {
        centred[..n - lag]
            .iter()
            .zip(&centred[lag..])
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / (n - lag) as f64
    };
    let energy = acf(0);
    if energy <= 0.0 {
        return None;
    }
    let raw: Vec<f64> = (min_lag - 1..=max_lag + 1).map(acf).collect();
    let weighted: Vec<f64> = raw
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let bpm = env.rate * 60.0 / (min_lag - 1 + i) as f64;
            let octaves = (bpm / PRIOR_BPM).log2() / PRIOR_OCTAVES;
            value * (-0.5 * octaves * octaves).exp()
        })
        .collect();
    // `weighted[i]` is lag `min_lag - 1 + i`; search the inner range so both
    // neighbours exist for the parabolic fit.
    let best = (1..weighted.len() - 1).max_by(|&a, &b| weighted[a].total_cmp(&weighted[b]))?;
    if weighted[best] <= 0.0 {
        return None;
    }
    let (a, b, c) = (weighted[best - 1], weighted[best], weighted[best + 1]);
    let denom = a - 2.0 * b + c;
    let offset = if denom.abs() > 1e-12 {
        (0.5 * (a - c) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some((
        (min_lag - 1 + best) as f64 + offset,
        (raw[best] / energy).max(0.0),
    ))
}

/// Ellis-style dynamic-programming beat tracking: beat positions (envelope
/// indices) that balance onset strength against a steady period.
fn track_beats(env: &[f64], period: f64) -> Vec<usize> {
    let n = env.len();
    let mut score = vec![0.0f64; n];
    let mut back = vec![usize::MAX; n];
    for t in 0..n {
        let lo = (t as f64 - 2.0 * period).round().max(0.0) as usize;
        let hi = t as f64 - (period / 2.0).round();
        let mut best = 0.0;
        if hi >= 0.0 {
            let hi = (hi as usize).min(t.saturating_sub(1));
            for (p, &previous) in score.iter().enumerate().take(hi + 1).skip(lo) {
                let gap = (t - p) as f64 / period;
                let candidate = previous - TIGHTNESS * gap.ln().powi(2);
                if back[t] == usize::MAX || candidate > best {
                    best = candidate;
                    back[t] = p;
                }
            }
        }
        score[t] = env[t] + if back[t] == usize::MAX { 0.0 } else { best };
    }
    let tail_start = n.saturating_sub(period.ceil() as usize);
    let Some(mut t) = (tail_start..n).max_by(|&a, &b| score[a].total_cmp(&score[b])) else {
        return Vec::new();
    };
    let mut beats = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    beats
}

/// Kurtosis of the onset envelope: sparse, spiky envelopes (drums, picked
/// attacks) score high; smooth modulation (vibrato, swells, tones beating
/// against each other) scores low even when it is periodic.
fn kurtosis(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    if var <= 0.0 {
        return 0.0;
    }
    values.iter().map(|v| (v - mean).powi(4)).sum::<f64>() / n / (var * var)
}

/// Grid confidence, 0..1: periodic onsets at the chosen tempo × impulsive
/// onsets (rhythm rather than modulation) × steady tracked beats.
fn confidence(periodicity: f64, impulsiveness: f64, beats: &[usize]) -> f64 {
    if beats.len() < 8 {
        return 0.0;
    }
    let intervals: Vec<f64> = beats.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
    let mean_ibi = intervals.iter().sum::<f64>() / intervals.len() as f64;
    let cv = (intervals
        .iter()
        .map(|i| (i - mean_ibi).powi(2))
        .sum::<f64>()
        / intervals.len() as f64)
        .sqrt()
        / mean_ibi;
    ((periodicity - 0.08) / 0.25).clamp(0.0, 1.0)
        * ((impulsiveness - 6.0) / 6.0).clamp(0.0, 1.0)
        * (1.0 - 4.0 * cv).clamp(0.0, 1.0)
}

/// Tempo, beat positions, and confidence for `clip`, or `None` when it is
/// too short or has no onsets at all.
pub fn analyze_beats(clip: &Clip) -> Option<BeatGrid> {
    grid_from_envelope(&onset_envelope(clip)?)
}

/// `analyze_beats` from an onset envelope (the clip's, or a whole track's
/// streamed one in `analysis`).
pub(crate) fn grid_from_envelope(env: &Envelope) -> Option<BeatGrid> {
    let (period, periodicity) = estimate_period(env)?;
    let beats = track_beats(&env.values, period);
    if beats.len() < 4 {
        return None;
    }
    let confidence = confidence(periodicity, kurtosis(&env.values), &beats);
    // Least-squares line through the beat indices gives a precise period and
    // phase; the fitted grid is steadier than individual DP picks.
    let count = beats.len() as f64;
    let mean_i = (count - 1.0) / 2.0;
    let mean_t = beats.iter().sum::<usize>() as f64 / count;
    let (mut num, mut den) = (0.0, 0.0);
    for (i, &b) in beats.iter().enumerate() {
        num += (i as f64 - mean_i) * (b as f64 - mean_t);
        den += (i as f64 - mean_i).powi(2);
    }
    let slope = if den > 0.0 { num / den } else { period };
    let intercept = mean_t - slope * mean_i;
    // Envelope frame k covers analysis samples [k*HOP, k*HOP + FFT_SIZE); its
    // onset sits near the window centre.
    let to_seconds =
        |frame: f64| (frame * HOP as f64 + FFT_SIZE as f64 / 2.0) / (env.rate * HOP as f64);
    let period_s = slope / env.rate;
    let beats_s: Vec<f64> = (0..beats.len())
        .map(|i| to_seconds(intercept + slope * i as f64))
        .collect();
    let strength = beats
        .iter()
        .map(|&b| {
            env.values[b.saturating_sub(1)..(b + 2).min(env.values.len())]
                .iter()
                .copied()
                .fold(0.0, f64::max)
        })
        .collect();
    Some(BeatGrid {
        bpm: 60.0 / period_s,
        period_s,
        beats_s,
        strength,
        confidence,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    /// Equal-power overlap of the (trimmed) tail and head.
    Crossfade,
    /// Overlap aligned beat-to-beat and sized in whole beats.
    BeatMatched,
    /// The outputs could not overlap; the tail faded out on its own.
    FadeOut,
    /// Auto heard a continuous recording: no overlap, no trim.
    Gapless,
}

/// What a transition did, for A/B listening notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionReport {
    pub kind: TransitionKind,
    pub overlap_ms: u32,
    pub trimmed_out_ms: u32,
    pub trimmed_in_ms: u32,
    pub resampled: bool,
    pub out_bpm: Option<f32>,
    pub in_bpm: Option<f32>,
    pub out_confidence: Option<f32>,
    pub in_confidence: Option<f32>,
    pub beats: Option<u32>,
    /// Why beat matching did not apply, when it was asked for (or another
    /// planning remark).
    pub note: Option<String>,
    pub style: TransitionStyle,
    /// Audible outgoing audio dropped after the overlap (its fade or ending).
    pub cut_out_ms: u32,
    /// Incoming intro skipped beyond its leading silence.
    pub cut_in_ms: u32,
    /// Blend's level ride: how far under its own level the incoming track
    /// entered (0 = none).
    #[serde(default)]
    pub ride_db: f32,
    /// Why Auto picked `style` (only when the setting is Auto).
    #[serde(default)]
    pub auto_reason: Option<String>,
    /// What the planner measured, for the transition log (AM-D18).
    #[serde(skip)]
    pub features: Option<TransitionFeatures>,
    /// The outgoing track's end was planned from its stored analysis, not
    /// measured on the tail (V2 T42).
    #[serde(default)]
    pub stored_end: bool,
    /// The incoming track's start was planned from its stored analysis.
    #[serde(default)]
    pub stored_start: bool,
    /// The outgoing track's stored length minus where its tail ended, in ms
    /// (positive: the stored track is longer), whenever the engine looked at
    /// a stored end, used or not; null otherwise. For tuning the tolerance
    /// from real plays (T47).
    #[serde(default)]
    pub stored_length_diff_ms: Option<i32>,
    /// Set when AutoMix2 planned and rendered this transition (AM2-D10);
    /// the fields above then describe it only loosely.
    #[serde(default)]
    pub automix2: Option<crate::automix2::Am2Report>,
}

/// How to cross from the held-back tail into the next track. Tail frames are
/// at the tail's rate; `incoming_skip_frames` and `ride_frames` at the head's.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionPlan {
    /// Tail frames played on their own before the overlap.
    pub preroll_frames: usize,
    /// Tail frames overlapped with the incoming track; the rest is dropped.
    pub mix_frames: usize,
    /// Incoming frames skipped before the overlap starts.
    pub incoming_skip_frames: usize,
    /// How the two tracks trade places across the overlap.
    pub shape: MixShape,
    /// The incoming track's level ride from the overlap start (dB under its
    /// own level, back to unity over `ride_frames`); 0 = none.
    pub ride_db: f64,
    pub ride_frames: usize,
    pub report: TransitionReport,
}

#[derive(Debug, Clone, PartialEq)]
struct Alignment {
    preroll_s: f64,
    mix_s: f64,
    skip_s: f64,
    /// The outgoing beat the incoming centre beat lands on.
    centre_s: f64,
    beats: u32,
}

/// Every other beat, keeping the phase with the stronger onsets.
fn halve(grid: &BeatGrid) -> (Vec<f64>, f64) {
    let phase_strength = |phase: usize| grid.strength.iter().skip(phase).step_by(2).sum::<f64>();
    let phase = usize::from(phase_strength(1) > phase_strength(0));
    (
        grid.beats_s
            .iter()
            .skip(phase)
            .step_by(2)
            .copied()
            .collect(),
        grid.period_s * 2.0,
    )
}

fn align(
    out: &BeatGrid,
    inn: &BeatGrid,
    target_s: f64,
    tail_end_s: f64,
) -> Result<Alignment, String> {
    if out.confidence < CONFIDENCE_FLOOR || inn.confidence < CONFIDENCE_FLOOR {
        return Err(format!(
            "beat confidence too low (out {:.2}, in {:.2})",
            out.confidence, inn.confidence
        ));
    }
    // Octave relations (half-time sections, double-time drums) match on the
    // slower grid.
    let ratio = inn.period_s / out.period_s;
    let ((ob, op), (ib, ip)) = if (ratio / 2.0 - 1.0).abs() <= MAX_TEMPO_DIFF {
        (halve(out), (inn.beats_s.clone(), inn.period_s))
    } else if (ratio * 2.0 - 1.0).abs() <= MAX_TEMPO_DIFF {
        ((out.beats_s.clone(), out.period_s), halve(inn))
    } else {
        (
            (out.beats_s.clone(), out.period_s),
            (inn.beats_s.clone(), inn.period_s),
        )
    };
    let diff = (op - ip).abs();
    if diff / op > MAX_TEMPO_DIFF {
        return Err(format!(
            "tempos too far apart ({:.0} vs {:.0} BPM)",
            out.bpm, inn.bpm
        ));
    }
    for beats in [16usize, 8, 4] {
        let span = beats as f64 * op;
        if span > 1.25 * target_s.max(4.0 * op) || beats as f64 / 2.0 * diff > MAX_DRIFT_S {
            continue;
        }
        let half = beats / 2;
        if ib.len() <= half {
            continue;
        }
        // The latest outgoing window that ends before the audible end.
        let Some(k) = (0..ob.len())
            .rev()
            .find(|&k| k + half < ob.len() && ob[k] + span <= tail_end_s + 1e-9)
        else {
            continue;
        };
        let delta = ob[k + half] - ib[half];
        let preroll_s = ob[k].max(delta).max(0.0);
        let skip_s = preroll_s - delta;
        let mix_s = ob[k] + span - preroll_s;
        if mix_s < 2.0 * op {
            continue;
        }
        return Ok(Alignment {
            preroll_s,
            mix_s,
            skip_s,
            centre_s: ob[k + half],
            beats: beats as u32,
        });
    }
    Err("beats drift too far for even a 4-beat overlap".into())
}

fn ms(frames: usize, rate: u32) -> u32 {
    (frames as f64 * 1000.0 / rate.max(1) as f64).round() as u32
}

/// Plan the crossing from `tail` into the track whose opening is `head`.
/// Classic without any AutoMix toggle is the plain Track 7 crossfade: the
/// last `duration_ms` of the tail overlap the start of the next track.
pub fn plan_transition(
    tail: &Clip,
    head: Option<&Clip>,
    settings: &CrossfadeSettings,
) -> TransitionPlan {
    plan_from_measures(None, None, tail, head, settings)
}

/// Stored measures of one side and the ReplayGain that side plays with, in
/// dB (0 when ReplayGain is off): the plan adds it to the stored levels and
/// moves the silence threshold by it.
#[derive(Debug)]
pub struct Gained<'a, M> {
    pub measures: &'a M,
    pub gain_db: f64,
}

impl<M> Clone for Gained<'_, M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Gained<'_, M> {}

/// Plan the crossing like `plan_transition`, answering each side's questions
/// from its stored measures when it has them (V2 T42) and from its clip
/// otherwise; with neither stored this is `plan_transition`. The clips still
/// carry the audio that is mixed, with each side's ReplayGain applied, and
/// still size the plan (frames and rates). `end` must describe the track
/// whose last frames `tail` holds (the tail ends where the track ends);
/// `start` the track whose first frames `head` holds, and it is only used
/// with a head.
pub fn plan_from_measures(
    end: Option<Gained<EndMeasures>>,
    start: Option<Gained<StartMeasures>>,
    tail: &Clip,
    head: Option<&Clip>,
    settings: &CrossfadeSettings,
) -> TransitionPlan {
    let out = Out {
        clip: *tail,
        stored: end,
    };
    let inn = head.map(|h| In {
        clip: *h,
        stored: start,
    });
    let inn = inn.as_ref();
    let mut plan = match settings.style {
        TransitionStyle::Classic => plan_classic(&out, inn, settings),
        TransitionStyle::Quick => plan_quick(&out, inn, settings),
        TransitionStyle::Blend => plan_blend(&out, inn, settings),
        TransitionStyle::Auto => plan_auto(&out, inn, settings),
    };
    if active(settings) && plan.report.features.is_none() {
        plan.report.features = features_of(&out, inn);
    }
    plan.report.stored_end = end.is_some();
    plan.report.stored_start = inn.is_some_and(|i| i.stored.is_some());
    plan
}

/// Auto's pick for a pair, with the reason shown in the readout (AM-D18).
/// `None` style means gapless.
fn pick_style(f: &TransitionFeatures) -> (Option<TransitionStyle>, &'static str) {
    use EndingKind::*;
    match f.ending {
        HardStop
            if f.cold_open
                && f.trailing_silence_s < CONTINUOUS_GAP_S
                && f.lead_silence_s < CONTINUOUS_GAP_S =>
        {
            (None, "continuous recording")
        }
        Sparse => (Some(TransitionStyle::Quick), "sparse ending: let it finish"),
        FadeOut if f.decline_s >= LONG_FADE_S => {
            (Some(TransitionStyle::Blend), "long fade-out: cut it")
        }
        FadeOut => (Some(TransitionStyle::Quick), "short fade-out"),
        RingOut => (Some(TransitionStyle::Quick), "rings out"),
        HardStop if !f.cold_open && f.intro_s >= SLOW_INTRO_S => (
            Some(TransitionStyle::Classic),
            "hard stop into a slow intro",
        ),
        HardStop => (Some(TransitionStyle::Quick), "hard stop"),
    }
}

/// No overlap and nothing trimmed: the tail plays out and the next track
/// follows sample to sample.
fn plan_gapless(out: &Out, inn: Option<&In>) -> TransitionPlan {
    let frames = out.clip.frames();
    let mut report = base_report(TransitionStyle::Classic, out, inn, frames, 0);
    report.kind = TransitionKind::Gapless;
    TransitionPlan {
        preroll_frames: frames,
        mix_frames: 0,
        incoming_skip_frames: 0,
        shape: MixShape::EqualPower,
        ride_db: 0.0,
        ride_frames: 0,
        report,
    }
}

/// Auto (AM-D18): beat-matched Blend when beat matching is on and both grids
/// agree; otherwise a style from how the outgoing track ends and the next
/// opens. Silence is always trimmed. The report names the picked style.
fn plan_auto(out: &Out, inn: Option<&In>, settings: &CrossfadeSettings) -> TransitionPlan {
    let Some(f) = features_of(out, inn) else {
        let mut plan = plan_classic(
            out,
            inn,
            &CrossfadeSettings {
                trim_silence: true,
                ..settings.clone()
            },
        );
        plan.report.auto_reason = Some("next track not measured: crossfade".into());
        return plan;
    };
    let with = |style| CrossfadeSettings {
        style,
        trim_silence: true,
        ..settings.clone()
    };
    let mut plan = None;
    if settings.beat_match && f.ending != EndingKind::Sparse {
        let blend = plan_blend(out, inn, &with(TransitionStyle::Blend));
        if blend.report.kind == TransitionKind::BeatMatched {
            plan = Some((blend, "tempos match"));
        }
    }
    let (mut plan, reason) = plan.unwrap_or_else(|| {
        let (style, reason) = pick_style(&f);
        let no_beats = |style| CrossfadeSettings {
            beat_match: false,
            ..with(style)
        };
        let plan = match style {
            None => plan_gapless(out, inn),
            Some(TransitionStyle::Quick) => plan_quick(out, inn, &no_beats(TransitionStyle::Quick)),
            Some(TransitionStyle::Blend) => plan_blend(out, inn, &no_beats(TransitionStyle::Blend)),
            Some(_) => plan_classic(out, inn, &no_beats(TransitionStyle::Classic)),
        };
        (plan, reason)
    });
    plan.report.auto_reason = Some(reason.into());
    plan.report.features = Some(f);
    plan
}

/// The tail's audible end and the head's leading silence, when trimming.
fn edges(out: &Out, inn: Option<&In>, trim: bool) -> (usize, usize) {
    if !trim {
        return (out.clip.frames(), 0);
    }
    (out.audible_end(), inn.map_or(0, In::lead))
}

fn frames_at(seconds: f64, rate: u32) -> usize {
    (seconds * rate as f64).round() as usize
}

/// The outgoing side of a plan. Live, every answer is today's measurement
/// of the tail clip (so `plan_transition` plans exactly as before the
/// split); stored, it comes from the track's `EndMeasures` with the side's
/// gain, placed on the tail by its end (the tail's last frame is the
/// track's last).
#[derive(Clone, Copy)]
struct Out<'a> {
    clip: Clip<'a>,
    stored: Option<Gained<'a, EndMeasures>>,
}

impl<'a> Out<'a> {
    fn live(clip: Clip<'a>) -> Self {
        Out { clip, stored: None }
    }

    /// One past the last audible frame of the tail; 0 when it is silent.
    fn audible_end(&self) -> usize {
        let (frames, rate) = (self.clip.frames(), self.clip.rate);
        match self.stored {
            None => audible_bounds(&self.clip).map_or(0, |(_, end)| end),
            Some(s) => stored_audible_end(s.measures, s.gain_db, frames, rate),
        }
    }

    /// How the tail's first `end` frames end.
    fn ending(&self, end: usize) -> Option<Ending> {
        match self.stored {
            None => ending(&self.clip.slice(0, end)),
            Some(s) => stored_ending(
                s.measures,
                s.gain_db,
                self.clip.frames(),
                self.clip.rate,
                end,
            ),
        }
    }

    /// The beat grid of the tail's first `end` frames.
    fn grid(&self, end: usize) -> Option<BeatGrid> {
        match self.stored {
            None => analyze_beats(&self.clip.slice(0, end)),
            Some(s) => stored_end_grid(s.measures, self.clip.frames(), self.clip.rate, end),
        }
    }
}

/// The incoming side: the head clip (live) or the track's `StartMeasures`
/// (the head's first frame is the track's first).
#[derive(Clone, Copy)]
struct In<'a> {
    clip: Clip<'a>,
    stored: Option<Gained<'a, StartMeasures>>,
}

impl<'a> In<'a> {
    fn live(clip: Clip<'a>) -> Self {
        In { clip, stored: None }
    }

    /// Leading silence to trim, capped at `MAX_LEAD_TRIM_S` and the head.
    fn lead(&self) -> usize {
        let head = &self.clip;
        match self.stored {
            None => {
                let cap = (MAX_LEAD_TRIM_S * head.rate as f64) as usize;
                audible_bounds(head)
                    .map_or(cap, |(start, _)| start)
                    .min(cap)
                    .min(head.frames())
            }
            Some(s) => stored_lead(s.measures, s.gain_db, head.frames(), head.rate),
        }
    }

    /// How the head opens from frame `from`.
    fn opening(&self, from: usize) -> Option<Opening> {
        match self.stored {
            None => opening(&self.clip.slice(from, self.clip.frames())),
            Some(s) => {
                let (lv, starts) = self.stored_window(s, from);
                opening_from(&lv, |i| starts[i])
            }
        }
    }

    /// The beat grid of the head from frame `from` (times from `from`).
    fn grid(&self, from: usize) -> Option<BeatGrid> {
        match self.stored {
            None => analyze_beats(&self.clip.slice(from, self.clip.frames())),
            Some(s) => stored_start_grid(s.measures, from, self.clip.frames(), self.clip.rate),
        }
    }

    /// The head's body level from frame `from`, for Blend's ride; `None`
    /// without any level block.
    fn ride_body(&self, from: usize) -> Option<f64> {
        let lv = match self.stored {
            None => levels(&self.clip.slice(from, self.clip.frames())),
            Some(s) => self.stored_window(s, from).0,
        };
        (!lv.smooth.is_empty()).then(|| percentile(&lv.smooth, 0.75))
    }

    fn stored_window(&self, s: Gained<StartMeasures>, from: usize) -> (Levels, Vec<usize>) {
        let span = from_to(from, self.clip.frames(), self.clip.rate);
        stored_start_window(s.measures, s.gain_db, span)
    }
}

/// A head span `[from, frames)` in seconds, with its rate.
fn from_to(from: usize, frames: usize, rate: u32) -> (f64, f64, u32) {
    let r = rate.max(1) as f64;
    (from as f64 / r, frames as f64 / r, rate)
}

/// `In::lead` from stored measures, on a head of `frames`.
fn stored_lead(m: &StartMeasures, gain_db: f64, frames: usize, rate: u32) -> usize {
    let cap = (MAX_LEAD_TRIM_S * rate as f64) as usize;
    edge_at_gain(&m.silence_ms, gain_db)
        .map_or(cap, |ms| frames_at(ms / 1000.0, rate))
        .min(cap)
        .min(frames)
}

/// The stored start curve over a head span.
fn stored_start_window(
    m: &StartMeasures,
    gain_db: f64,
    (lo_s, hi_s, rate): (f64, f64, u32),
) -> (Levels, Vec<usize>) {
    let curve = &m.levels;
    curve_window(
        curve,
        gain_db,
        |j| curve.from_s + j as f64 * curve.block_s,
        lo_s,
        hi_s,
        rate,
    )
}

/// A stored silence edge (ms) at playback gain `gain_db`: interpolated
/// between the two 1 dB steps around it, or the nearer step when only one
/// of them is audible. `None`: nothing is audible at that gain.
fn edge_at_gain(edges: &[Option<u32>], gain_db: f64) -> Option<f64> {
    let top = edges.len().saturating_sub(1) as f64;
    let x = (gain_db + EDGE_GAIN_SPAN_DB as f64).clamp(0.0, top);
    let (lo, hi) = (x.floor() as usize, x.ceil() as usize);
    let frac = x - lo as f64;
    let at = |i: usize| edges.get(i).copied().flatten();
    match (at(lo), at(hi)) {
        (Some(a), Some(b)) => Some(a as f64 + (b as f64 - a as f64) * frac),
        (a, b) => if frac < 0.5 { a } else { b }.map(f64::from),
    }
}

/// The blocks of a stored curve that fall in `[lo_s, hi_s)` of clip time
/// (block `j` starts at `at(j)`), as `Levels` with `gain_db` added, and each
/// block's start frame from `lo_s`. A block counts when most of it is
/// inside, which places it within half a block (25 ms) of the live one.
fn curve_window(
    curve: &LevelCurve,
    gain_db: f64,
    at: impl Fn(usize) -> f64,
    lo_s: f64,
    hi_s: f64,
    rate: u32,
) -> (Levels, Vec<usize>) {
    let half = curve.block_s / 2.0;
    let last = frames_at((hi_s - lo_s).max(0.0), rate);
    let mut power = Vec::new();
    let mut starts = Vec::new();
    for (j, &db10) in curve.db10.iter().enumerate() {
        let start = at(j);
        if start < lo_s - half {
            continue;
        }
        if start >= hi_s - half {
            break;
        }
        power.push(10f64.powf((db10 as f64 / 10.0 + gain_db) / 10.0));
        starts.push(frames_at((start - lo_s).max(0.0), rate).min(last));
    }
    let block = frames_at(curve.block_s, rate).max(1);
    (levels_from_power(&power, block), starts)
}

/// `Out::audible_end` from stored measures, on a tail of `frames`.
pub(crate) fn stored_audible_end(m: &EndMeasures, gain_db: f64, frames: usize, rate: u32) -> usize {
    edge_at_gain(&m.silence_ms, gain_db)
        .map_or(0, |ms| frames.saturating_sub(frames_at(ms / 1000.0, rate)))
}

/// `Out::ending` from stored measures, on a tail of `frames`.
fn stored_ending(
    m: &EndMeasures,
    gain_db: f64,
    frames: usize,
    rate: u32,
    end: usize,
) -> Option<Ending> {
    let r = rate.max(1) as f64;
    let tail_s = frames as f64 / r;
    let curve = &m.levels;
    let (lv, starts) = curve_window(
        curve,
        gain_db,
        |j| tail_s - (curve.from_s - j as f64 * curve.block_s),
        0.0,
        end.min(frames) as f64 / r,
        rate,
    );
    let end = end.min(frames);
    ending_from(&lv, |i| starts.get(i).map_or(end, |&s| s.min(end)))
}

/// A stored grid's beats that fall in `[lo_s, hi_s]` of clip time, with the
/// window placed at `window_s`, re-timed from `lo_s`; `None` under 4 beats
/// (as `analyze_beats`).
fn stored_grid(g: &StoredGrid, window_s: f64, lo_s: f64, hi_s: f64) -> Option<BeatGrid> {
    let mut beats_s = Vec::new();
    let mut strength = Vec::new();
    for (i, &s) in g.strength.iter().enumerate() {
        let t = window_s + g.first_s + i as f64 * g.period_s;
        if t >= lo_s - 1e-9 && t <= hi_s + 1e-9 {
            beats_s.push(t - lo_s);
            strength.push(s as f64);
        }
    }
    (beats_s.len() >= 4).then_some(BeatGrid {
        bpm: g.bpm,
        period_s: g.period_s,
        beats_s,
        strength,
        confidence: g.confidence,
    })
}

fn stored_end_grid(m: &EndMeasures, frames: usize, rate: u32, end: usize) -> Option<BeatGrid> {
    let r = rate.max(1) as f64;
    let tail_s = frames as f64 / r;
    stored_grid(
        m.grid.as_ref()?,
        tail_s - m.grid_from_s,
        0.0,
        end.min(frames) as f64 / r,
    )
}

fn stored_start_grid(m: &StartMeasures, from: usize, frames: usize, rate: u32) -> Option<BeatGrid> {
    let r = rate.max(1) as f64;
    stored_grid(m.grid.as_ref()?, 0.0, from as f64 / r, frames as f64 / r)
}

/// The summaries `analyze_track` stores: what the planner reads from stored
/// measures at 0 dB through a tail (head) of `window_s`, for readouts and
/// mixes.
pub(crate) fn end_summary(m: &EndMeasures, duration_s: f64, rate: u32) -> Option<EndSummary> {
    let frames = frames_at(duration_s.min(SUMMARY_WINDOW_S), rate);
    let audible_end = stored_audible_end(m, 0.0, frames, rate);
    let e = stored_ending(m, 0.0, frames, rate, audible_end)?;
    let secs = |f: usize| f as f64 / rate.max(1) as f64;
    let fade_start = e.fade_start.min(audible_end);
    Some(EndSummary {
        ending: e.kind(audible_end, rate),
        trailing_silence_s: secs(frames - audible_end),
        decline_s: secs(audible_end - fade_start),
        fade_start_s: secs(frames - fade_start),
        body_db: e.body_db,
    })
}

pub(crate) fn start_summary(m: &StartMeasures, duration_s: f64, rate: u32) -> Option<StartSummary> {
    let frames = frames_at(duration_s.min(SUMMARY_WINDOW_S), rate);
    let lead = stored_lead(m, 0.0, frames, rate);
    let (lv, starts) = stored_start_window(m, 0.0, from_to(lead, frames, rate));
    let o = opening_from(&lv, |i| starts[i])?;
    let secs = |f: usize| f as f64 / rate.max(1) as f64;
    Some(StartSummary {
        lead_silence_s: secs(lead),
        cold_open: o.cold,
        intro_s: secs(o.entry),
        body_db: o.body_db,
    })
}

/// A crossfade report before any overlap is chosen.
fn base_report(
    style: TransitionStyle,
    out: &Out,
    inn: Option<&In>,
    audible_end: usize,
    lead: usize,
) -> TransitionReport {
    let tail = &out.clip;
    TransitionReport {
        kind: TransitionKind::Crossfade,
        overlap_ms: 0,
        trimmed_out_ms: ms(tail.frames() - audible_end, tail.rate),
        trimmed_in_ms: inn.map_or(0, |i| ms(lead, i.clip.rate)),
        resampled: false,
        out_bpm: None,
        in_bpm: None,
        out_confidence: None,
        in_confidence: None,
        beats: None,
        note: None,
        style,
        cut_out_ms: 0,
        cut_in_ms: 0,
        ride_db: 0.0,
        auto_reason: None,
        features: None,
        stored_end: false,
        stored_start: false,
        stored_length_diff_ms: None,
        automix2: None,
    }
}

/// Beat grids of the outgoing window and the incoming opening, recorded in
/// the report; `None` (with a note) when either is missing.
fn grids(
    out: &Out,
    inn: Option<&In>,
    tail_end: usize,
    head_start: usize,
    report: &mut TransitionReport,
) -> Option<(BeatGrid, BeatGrid)> {
    let Some(inn) = inn else {
        report.note = Some("next track was not decoded ahead in time".into());
        return None;
    };
    let (out, inn) = (out.grid(tail_end), inn.grid(head_start));
    report.out_bpm = out.as_ref().map(|g| g.bpm as f32);
    report.in_bpm = inn.as_ref().map(|g| g.bpm as f32);
    report.out_confidence = out.as_ref().map(|g| g.confidence as f32);
    report.in_confidence = inn.as_ref().map(|g| g.confidence as f32);
    match (out, inn) {
        (Some(out), Some(inn)) => Some((out, inn)),
        _ => {
            report.note = Some("no beat grid (too short or no onsets)".into());
            None
        }
    }
}

/// Track 7 (plus the 7b toggles): the last `duration_ms` of audible audio,
/// equal power.
fn plan_classic(out: &Out, inn: Option<&In>, settings: &CrossfadeSettings) -> TransitionPlan {
    let tail = &out.clip;
    let target_frames = frames_at(settings.duration_ms as f64 / 1000.0, tail.rate);
    let (audible_end, lead) = edges(out, inn, settings.trim_silence);
    let mix = target_frames.min(audible_end);
    let mut report = base_report(TransitionStyle::Classic, out, inn, audible_end, lead);
    report.overlap_ms = ms(mix, tail.rate);
    let mut plan = TransitionPlan {
        preroll_frames: audible_end - mix,
        mix_frames: mix,
        incoming_skip_frames: lead,
        shape: MixShape::EqualPower,
        ride_db: 0.0,
        ride_frames: 0,
        report,
    };
    if !settings.beat_match {
        return plan;
    }
    let head_rate = inn.map_or(tail.rate, |i| i.clip.rate);
    let Some((out, inn)) = grids(out, inn, audible_end, lead, &mut plan.report) else {
        return plan;
    };
    let target_s = settings.duration_ms as f64 / 1000.0;
    let tail_end_s = audible_end as f64 / tail.rate as f64;
    match align(&out, &inn, target_s, tail_end_s) {
        Ok(a) => {
            let preroll = frames_at(a.preroll_s, tail.rate).min(audible_end);
            let mix = frames_at(a.mix_s, tail.rate).min(audible_end - preroll);
            plan.preroll_frames = preroll;
            plan.mix_frames = mix;
            plan.incoming_skip_frames = lead + frames_at(a.skip_s, head_rate);
            plan.report.kind = TransitionKind::BeatMatched;
            plan.report.overlap_ms = ms(mix, tail.rate);
            plan.report.beats = Some(a.beats);
        }
        Err(reason) => plan.report.note = Some(reason),
    }
    plan
}

/// A short overlap once the outgoing track has died down (AM-D9, retuned by
/// AM-D17): the overlap starts where the outgoing track has dropped
/// `QUIET_DB`, so the next one never lands on top of it, and may run on into
/// its trailing silence; the incoming track fades in over `QUICK_ATTACK_S`
/// (`QUICK_COLD_ATTACK_S` for a loud opening). A hard stop overlaps its last
/// `QUICK_HARD_S`.
fn plan_quick(out: &Out, inn: Option<&In>, settings: &CrossfadeSettings) -> TransitionPlan {
    let tail = &out.clip;
    let rate = tail.rate;
    let (audible_end, lead) = edges(out, inn, true);
    let setting_s = settings.duration_ms as f64 / 1000.0;
    let ending = out.ending(audible_end);
    let quiet = ending.map_or(audible_end, |e| e.quiet);
    let hard = ending.is_none_or(|e| e.kind(audible_end, rate) == EndingKind::HardStop);
    let cold = inn.and_then(|i| i.opening(lead)).is_some_and(|o| o.cold);
    let attack_s = (if cold {
        QUICK_COLD_ATTACK_S
    } else {
        QUICK_ATTACK_S
    })
    .min(setting_s);
    let (start, mix) = if hard {
        let len = frames_at(setting_s.min(QUICK_HARD_S), rate).min(audible_end);
        (audible_end - len, len)
    } else {
        let len = frames_at(setting_s.min(QUICK_MAX_S), rate);
        let start = quiet.min(tail.frames().saturating_sub(len));
        (start, len.min(tail.frames() - start))
    };
    let mut report = base_report(TransitionStyle::Quick, out, inn, audible_end, lead);
    report.overlap_ms = ms(mix, rate);
    report.cut_out_ms = ms(audible_end.saturating_sub(start + mix), rate);
    if cold {
        report.note = Some("next track opens loud: short fade-in".into());
    }
    let attack = (frames_at(attack_s, rate) as f64 / mix.max(1) as f64).min(1.0);
    TransitionPlan {
        preroll_frames: start,
        mix_frames: mix,
        incoming_skip_frames: lead,
        shape: MixShape::Quick { attack },
        ride_db: 0.0,
        ride_frames: 0,
        report,
    }
}

/// A bass swap of `SWAP_S` centred at `centre` (fraction of a `mix_s` overlap).
fn bass_swap(centre: f64, mix_s: f64) -> MixShape {
    let half = (SWAP_S / 2.0 / mix_s.max(1e-9)).min(0.5);
    MixShape::BassSwap {
        swap_start: (centre - half).clamp(0.0, 1.0),
        swap_end: (centre + half).clamp(0.0, 1.0),
    }
}

/// Apple-style (AM-D10): the overlap ends where the outgoing fade starts, so
/// that fade is cut; the incoming track skips a slow intro so it reaches its
/// body as the overlap ends; the lows swap at the centre. A sparse ending
/// (AM-D15) is kept instead: the overlap ends where it dies down, full band.
/// The incoming track rides in at the outgoing level (AM-D14).
fn plan_blend(out: &Out, inn: Option<&In>, settings: &CrossfadeSettings) -> TransitionPlan {
    let mut plan = plan_blend_window(out, inn, settings);
    let Some(inn) = inn else {
        return plan;
    };
    let tail = &out.clip;
    let rate = tail.rate;
    let overlap = tail.slice(plan.preroll_frames, plan.preroll_frames + plan.mix_frames);
    let start = plan.incoming_skip_frames;
    let ride = ride_db(&overlap, inn, start);
    if ride < -0.5 {
        let mix_s = plan.mix_frames as f64 / rate as f64;
        plan.ride_db = ride;
        plan.ride_frames = frames_at(mix_s + RIDE_RECOVER_S, inn.clip.rate);
        plan.report.ride_db = ride as f32;
    }
    plan
}

fn plan_blend_window(out: &Out, inn: Option<&In>, settings: &CrossfadeSettings) -> TransitionPlan {
    let rate = out.clip.rate;
    let (audible_end, lead) = edges(out, inn, true);
    let len = frames_at(settings.duration_ms as f64 / 1000.0, rate);
    let ending = out.ending(audible_end);
    let sparse = ending.is_some_and(|e| e.sparse);
    let fade_start = match ending {
        Some(e) if e.sparse => e.quiet,
        Some(e) => e.fade_start,
        None => audible_end,
    };
    let end = fade_start
        .max(audible_end.saturating_sub(frames_at(MAX_CUT_OUT_S, rate)))
        .max(len.min(audible_end));
    let start = end.saturating_sub(len);
    let mix = end - start;
    let cut_in = inn.map_or(0, |i| {
        let entry = i.opening(lead).map_or(0, |o| o.entry);
        let mix_in = frames_at(mix as f64 / rate as f64, i.clip.rate);
        entry
            .saturating_sub(mix_in)
            .min(frames_at(MAX_CUT_IN_S, i.clip.rate))
    });
    let head_rate = inn.map_or(rate, |i| i.clip.rate);
    let mut report = base_report(TransitionStyle::Blend, out, inn, audible_end, lead);
    report.overlap_ms = ms(mix, rate);
    report.cut_out_ms = ms(audible_end - end, rate);
    report.cut_in_ms = ms(cut_in, head_rate);
    let mix_s = mix as f64 / rate as f64;
    if sparse {
        report.note = Some("sparse ending kept (no bass swap)".into());
    }
    let mut plan = TransitionPlan {
        preroll_frames: start,
        mix_frames: mix,
        incoming_skip_frames: lead + cut_in,
        // A sparse ending has no low end to swap: the incoming bass would
        // just jump in at the centre.
        shape: if sparse {
            MixShape::EqualPower
        } else {
            bass_swap(0.5, mix_s)
        },
        ride_db: 0.0,
        ride_frames: 0,
        report,
    };
    if !settings.beat_match || sparse {
        return plan;
    }
    let Some((out, inn)) = grids(out, inn, end, lead + cut_in, &mut plan.report) else {
        return plan;
    };
    let target_s = settings.duration_ms as f64 / 1000.0;
    match align(&out, &inn, target_s, end as f64 / rate as f64) {
        Ok(a) => {
            let preroll = frames_at(a.preroll_s, rate).min(end);
            let mix = frames_at(a.mix_s, rate).min(end - preroll);
            let skip = lead + cut_in + frames_at(a.skip_s, head_rate);
            plan.preroll_frames = preroll;
            plan.mix_frames = mix;
            plan.incoming_skip_frames = skip;
            plan.shape = bass_swap((a.centre_s - a.preroll_s) / a.mix_s.max(1e-9), a.mix_s);
            plan.report.kind = TransitionKind::BeatMatched;
            plan.report.overlap_ms = ms(mix, rate);
            plan.report.beats = Some(a.beats);
            plan.report.cut_out_ms = ms(audible_end - preroll - mix, rate);
            plan.report.cut_in_ms = ms(skip - lead, head_rate);
        }
        Err(reason) => plan.report.note = Some(reason),
    }
    plan
}

/// Whether any AutoMix behaviour is on; all off is the exact Track 7 path.
pub fn active(settings: &CrossfadeSettings) -> bool {
    settings.style != TransitionStyle::Classic || settings.trim_silence || settings.beat_match
}

/// Seconds of decoded audio worth pre-reading from the next track.
pub fn head_seconds(settings: &CrossfadeSettings) -> f64 {
    if active(settings) {
        AUTOMIX_HEAD_S
    } else {
        0.0
    }
}

/// Extra tail held back beyond the crossfade, so every style has room to
/// move the overlap earlier (AM-D11).
pub fn extra_hold_ms(settings: &CrossfadeSettings) -> u32 {
    if active(settings) {
        AUTOMIX_HOLD_MS
    } else {
        0
    }
}

/// A transition rendered offline for the replay lab (AM-D12): a few seconds
/// of the outgoing track, the overlap, and a few seconds of the incoming one,
/// interleaved in the incoming track's format.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
    pub report: TransitionReport,
    pub overlap_start_ms: u32,
    pub overlap_end_ms: u32,
}

/// Plan the crossing from `tail` into `head` with `settings` and mix it the
/// way the engine would (same `Tail` mixer), without DSP.
pub fn render_transition(tail: &Clip, head: &Clip, settings: &CrossfadeSettings) -> Rendered {
    render_from_measures(None, None, tail, head, settings)
}

/// `render_transition`, planned with stored measures for either side (as
/// `plan_from_measures`).
pub fn render_from_measures(
    end: Option<Gained<EndMeasures>>,
    start: Option<Gained<StartMeasures>>,
    tail: &Clip,
    head: &Clip,
    settings: &CrossfadeSettings,
) -> Rendered {
    let mut plan = plan_from_measures(end, start, tail, Some(head), settings);
    let (rate, channels) = (head.rate, head.channels.max(1));
    let tail_ch = tail.channels.max(1);
    let same = tail.rate == head.rate && tail_ch == channels;
    plan.report.resampled = !same;
    let part = |from: usize, to: usize| {
        let part = Tail::from_normalized(
            tail.samples[from * tail_ch..to * tail_ch].to_vec(),
            tail_ch,
            false,
        );
        if same {
            part
        } else {
            part.converted(tail.rate, rate, channels)
        }
    };
    let preroll = plan.preroll_frames.min(tail.frames());
    let mix_end = (preroll + plan.mix_frames).min(tail.frames());
    let context = frames_at(REPLAY_CONTEXT_S, tail.rate);
    let mut out: Vec<f64> = part(preroll.saturating_sub(context), preroll)
        .remaining()
        .to_vec();
    let overlap_start = out.len() / channels;
    let mut overlap = part(preroll, mix_end);
    overlap.set_shape(plan.shape, rate);
    let overlap_end = overlap_start + overlap.frames();
    let stop = overlap_end + frames_at(REPLAY_CONTEXT_S, rate);
    let mut pos = plan.incoming_skip_frames.min(head.frames());
    let mut ride = GainRide::new(plan.ride_db, plan.ride_frames, channels);
    while pos < head.frames() && out.len() / channels < stop {
        let next = (pos + 4096).min(head.frames());
        let chunk = head.samples[pos * channels..next * channels]
            .iter()
            .map(|&s| s as f32)
            .collect();
        let mut chunk = PcmBuffer::F32(chunk);
        if let Some(r) = ride.as_mut() {
            chunk = r.apply(chunk);
        }
        extend_normalized(&mut out, &overlap.mix_into(chunk));
        pos = next;
    }
    if !overlap.is_done() {
        // The opening ran out mid-overlap: the tail fades out on its own.
        extend_normalized(&mut out, &overlap.fade_out_remaining());
    }
    out.truncate(stop.max(overlap_end) * channels);
    Rendered {
        samples: out.iter().map(|&s| s as f32).collect(),
        channels,
        rate,
        report: plan.report,
        overlap_start_ms: ms(overlap_start, rate),
        overlap_end_ms: ms(overlap_end, rate),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rand::{RngExt, SeedableRng};

    /// The rate of the synthetic material below (shared with `beat` tests).
    pub(crate) const RATE: u32 = 44_100;

    fn settings(duration_ms: u32) -> CrossfadeSettings {
        CrossfadeSettings {
            duration_ms,
            ..Default::default()
        }
    }

    /// A stereo drum loop: a decaying low kick on every beat, a noisy hat on
    /// the off-beats, and a quiet noise floor. `offset_s` delays the first
    /// beat.
    pub(crate) fn drums(bpm: f64, seconds: f64, offset_s: f64, seed: u64) -> Vec<f64> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let frames = (seconds * RATE as f64) as usize;
        let mut mono = vec![0.0f64; frames];
        for s in mono.iter_mut() {
            *s = (rng.random::<f64>() - 0.5) * 0.01;
        }
        let period = 60.0 / bpm;
        let mut add = |at: f64, f: &dyn Fn(f64) -> f64, len: f64| {
            let start = (at * RATE as f64) as usize;
            for i in 0..(len * RATE as f64) as usize {
                if let Some(slot) = mono.get_mut(start + i) {
                    *slot += f(i as f64 / RATE as f64);
                }
            }
        };
        let mut t = offset_s;
        let mut hat_rng = rand::rngs::StdRng::seed_from_u64(seed ^ 0xA5);
        let hats: Vec<f64> = (0..4096).map(|_| hat_rng.random::<f64>() - 0.5).collect();
        while t < seconds {
            add(
                t,
                &|x| 0.8 * (2.0 * std::f64::consts::PI * 55.0 * x).sin() * (-x * 25.0).exp(),
                0.15,
            );
            let hat =
                |x: f64| 0.25 * hats[((x * RATE as f64) as usize) % hats.len()] * (-x * 60.0).exp();
            add(t + period / 2.0, &hat, 0.05);
            t += period;
        }
        mono.iter().flat_map(|&s| [s, s]).collect()
    }

    /// A dense band mix: kick on 1 and 3, snare on 2 and 4, straight-eighth
    /// hats, and a loud clipped sawtooth power chord with pick noise on every
    /// eighth (rock/metal), under `guitar` gain.
    pub(crate) fn band(bpm: f64, seconds: f64, offset_s: f64, guitar: f64, seed: u64) -> Vec<f64> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let frames = (seconds * RATE as f64) as usize;
        let period = 60.0 / bpm;
        let noise: Vec<f64> = (0..8192).map(|_| rng.random::<f64>() - 0.5).collect();
        let mut mono = vec![0.0f64; frames];
        for (n, slot) in mono.iter_mut().enumerate() {
            let t = n as f64 / RATE as f64;
            // Power chord (E2 + B2), clipped like a distorted amp, re-picked on
            // every eighth with a softer attack than the drums.
            let saw = |f: f64| 2.0 * (t * f).fract() - 1.0;
            let since_pick = (t - offset_s).rem_euclid(period / 2.0);
            let pick = 0.7 + 0.3 * (-since_pick * 8.0).exp();
            let chord = ((saw(82.41) + saw(123.47)) * 2.5).tanh() * pick;
            *slot = guitar * (chord + 0.3 * noise[n % noise.len()]);
        }
        let mut add = |at: f64, f: &dyn Fn(f64) -> f64, len: f64| {
            let start = (at * RATE as f64) as usize;
            for i in 0..(len * RATE as f64) as usize {
                if let Some(slot) = mono.get_mut(start + i) {
                    *slot += f(i as f64 / RATE as f64);
                }
            }
        };
        let mut beat = 0usize;
        let mut t = offset_s;
        while t < seconds {
            if beat.is_multiple_of(2) {
                add(
                    t,
                    &|x| 0.9 * (2.0 * std::f64::consts::PI * 55.0 * x).sin() * (-x * 25.0).exp(),
                    0.15,
                );
            } else {
                let snare = |x: f64| {
                    0.6 * (noise[((x * RATE as f64) as usize * 3) % noise.len()]
                        + 0.5 * (2.0 * std::f64::consts::PI * 190.0 * x).sin())
                        * (-x * 30.0).exp()
                };
                add(t, &snare, 0.12);
            }
            for half in [0.0, 0.5] {
                let hat = |x: f64| {
                    0.15 * noise[((x * RATE as f64) as usize * 7) % noise.len()] * (-x * 80.0).exp()
                };
                add(t + half * period, &hat, 0.04);
            }
            beat += 1;
            t += period;
        }
        mono.iter()
            .map(|s| s.clamp(-1.0, 1.0))
            .flat_map(|s| [s, s])
            .collect()
    }

    #[test]
    fn dense_band_mixes_keep_a_usable_grid() {
        for (bpm, guitar) in [(100.0, 0.25), (150.0, 0.35), (190.0, 0.3)] {
            let audio = band(bpm, 16.0, 0.2, guitar, bpm as u64 + 40);
            let grid = analyze_beats(&clip(&audio)).expect("grid");
            assert!(octave_match(grid.bpm, bpm), "{bpm}: found {:.2}", grid.bpm);
            assert!(
                grid.confidence >= CONFIDENCE_FLOOR,
                "{bpm} with guitar {guitar}: confidence {:.2}",
                grid.confidence
            );
            let step = grid.period_s.min(60.0 / bpm);
            for &b in &grid.beats_s {
                let phase = ((b - 0.2) / step).rem_euclid(1.0);
                assert!(phase.min(1.0 - phase) * step < 0.03, "{bpm}: beat {b:.3}");
            }
        }
    }

    fn clip(samples: &[f64]) -> Clip<'_> {
        Clip {
            samples,
            channels: 2,
            rate: RATE,
        }
    }

    fn octave_match(found: f64, expected: f64) -> bool {
        [0.5, 1.0, 2.0]
            .iter()
            .any(|m| (found / (expected * m) - 1.0).abs() < 0.01)
    }

    #[test]
    fn audible_bounds_skip_silence_on_both_ends() {
        let mut samples = vec![0.0; 2 * 1000];
        samples.extend(std::iter::repeat_n(0.5, 2 * 500));
        samples.extend(std::iter::repeat_n(0.0005, 2 * 300));
        assert_eq!(audible_bounds(&clip(&samples)), Some((1000, 1500)));
        assert_eq!(audible_bounds(&clip(&[0.0; 64])), None);
    }

    #[test]
    fn finds_tempo_and_phase_across_genres_tempi() {
        for (bpm, offset) in [(90.0, 0.31), (128.0, 0.12), (174.0, 0.05)] {
            let audio = drums(bpm, 16.0, offset, bpm as u64);
            let grid = analyze_beats(&clip(&audio)).expect("grid");
            assert!(octave_match(grid.bpm, bpm), "{bpm}: found {:.2}", grid.bpm);
            assert!(
                grid.confidence >= 0.5,
                "{bpm}: confidence {:.2}",
                grid.confidence
            );
            // Every detected beat sits on (a multiple of) the true grid.
            let period = 60.0 / bpm;
            let grid_period = grid.period_s.min(period);
            for &b in &grid.beats_s {
                let phase = ((b - offset) / grid_period).rem_euclid(1.0);
                let error = phase.min(1.0 - phase) * grid_period;
                // Onset detection reports attacks a constant ~15 ms early;
                // both sides of a transition share that bias, so alignment
                // (pinned to 15 ms below) is unaffected.
                assert!(error < 0.025, "{bpm}: beat {b:.3} off by {error:.4}s");
            }
        }
    }

    #[test]
    fn noise_and_sustained_chords_are_not_confident() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let noise: Vec<f64> = (0..RATE as usize * 12 * 2)
            .map(|_| (rng.random::<f64>() - 0.5) * 0.4)
            .collect();
        // A held chord as strings or a synth pad play it: gentle vibrato, a
        // slow swell, and a breathy noise layer.
        let mut breath = rand::rngs::StdRng::seed_from_u64(8);
        let pad: Vec<f64> = (0..RATE as usize * 12)
            .flat_map(|n| {
                let t = n as f64 / RATE as f64;
                let vibrato = 1.0 + 0.004 * (2.0 * std::f64::consts::PI * 5.3 * t).sin();
                let tone = [220.0, 277.18, 329.63]
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (2.0 * std::f64::consts::PI * f * vibrato * t + i as f64).sin())
                    .sum::<f64>();
                let s = (0.2 * tone + 0.02 * (breath.random::<f64>() - 0.5))
                    * (0.6 + 0.4 * (0.3 * t).sin());
                [s, s]
            })
            .collect();
        for (name, audio) in [("noise", &noise), ("pad", &pad)] {
            let confidence = analyze_beats(&clip(audio)).map_or(0.0, |g| g.confidence);
            assert!(
                confidence < CONFIDENCE_FLOOR,
                "{name}: confidence {confidence:.2}"
            );
        }
    }

    #[test]
    fn plain_settings_reproduce_the_track7_crossfade() {
        let tail = vec![0.3; 2 * RATE as usize * 8];
        let plan = plan_transition(&clip(&tail), None, &settings(6000));
        assert_eq!(plan.preroll_frames, 2 * RATE as usize);
        assert_eq!(plan.mix_frames, 6 * RATE as usize);
        assert_eq!(plan.incoming_skip_frames, 0);
        assert_eq!(plan.report.kind, TransitionKind::Crossfade);
        // A short tail (slow producer) overlaps all of it.
        let short = vec![0.3; 2 * RATE as usize * 3];
        let plan = plan_transition(&clip(&short), None, &settings(6000));
        assert_eq!(
            (plan.preroll_frames, plan.mix_frames),
            (0, 3 * RATE as usize)
        );
    }

    #[test]
    fn trim_moves_the_overlap_onto_audible_audio() {
        // 10 s of music then 2 s of silence; the head opens with 1 s of silence.
        let mut tail = vec![0.3; 2 * RATE as usize * 10];
        tail.extend(vec![0.0; 2 * RATE as usize * 2]);
        let mut head = vec![0.0; 2 * RATE as usize];
        head.extend(vec![0.3; 2 * RATE as usize * 3]);
        let mut s = settings(4000);
        s.trim_silence = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &s);
        assert_eq!(plan.mix_frames, 4 * RATE as usize);
        assert_eq!(plan.preroll_frames, 6 * RATE as usize);
        assert_eq!(plan.incoming_skip_frames, RATE as usize);
        assert_eq!(plan.report.trimmed_out_ms, 2000);
        assert_eq!(plan.report.trimmed_in_ms, 1000);
    }

    #[test]
    fn leading_trim_is_capped_for_quiet_intros() {
        let tail = vec![0.3; 2 * RATE as usize * 8];
        let mut head = vec![0.0; 2 * RATE as usize * 6];
        head.extend(vec![0.3; 2 * RATE as usize]);
        let mut s = settings(4000);
        s.trim_silence = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &s);
        assert_eq!(
            plan.incoming_skip_frames,
            (MAX_LEAD_TRIM_S * RATE as f64) as usize
        );
    }

    /// Beat positions of the incoming track, in tail time, after the plan.
    fn aligned_error(
        tail_bpm: f64,
        tail_offset: f64,
        head_bpm: f64,
        head_offset: f64,
        plan: &TransitionPlan,
    ) -> f64 {
        // The incoming frame at skip lands on tail frame preroll; its beats
        // follow at head positions offset + i * period.
        let skip_s = plan.incoming_skip_frames as f64 / RATE as f64;
        let preroll_s = plan.preroll_frames as f64 / RATE as f64;
        let mid_tail = preroll_s + plan.mix_frames as f64 / RATE as f64 / 2.0;
        let head_period = 60.0 / head_bpm;
        let tail_period = 60.0 / tail_bpm;
        // Nearest incoming beat to the overlap centre, in tail time.
        let head_time = mid_tail - preroll_s + skip_s;
        let i = ((head_time - head_offset) / head_period).round();
        let incoming_beat = head_offset + i * head_period - skip_s + preroll_s;
        let phase = ((incoming_beat - tail_offset) / tail_period).rem_euclid(1.0);
        phase.min(1.0 - phase) * tail_period
    }

    #[test]
    fn beat_match_aligns_near_tempos() {
        let tail = drums(128.0, 16.0, 0.12, 1);
        let head = drums(127.0, 12.0, 0.40, 2);
        let mut s = settings(6000);
        s.beat_match = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &s);
        assert_eq!(
            plan.report.kind,
            TransitionKind::BeatMatched,
            "{:?}",
            plan.report
        );
        let beats = plan.report.beats.unwrap();
        assert!((4..=16).contains(&beats));
        assert!(plan.preroll_frames + plan.mix_frames <= tail.len() / 2);
        let error = aligned_error(128.0, 0.12, 127.0, 0.40, &plan);
        assert!(error < 0.015, "misaligned by {error:.4}s: {plan:?}");
    }

    #[test]
    fn beat_match_accepts_octave_related_tempos() {
        let tail = drums(140.0, 16.0, 0.05, 3);
        let head = drums(70.0, 12.0, 0.20, 4);
        let mut s = settings(6000);
        s.beat_match = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &s);
        assert_eq!(
            plan.report.kind,
            TransitionKind::BeatMatched,
            "{:?}",
            plan.report
        );
    }

    #[test]
    fn beat_match_falls_back_with_a_reason() {
        let tail = drums(128.0, 16.0, 0.1, 5);
        let far = drums(100.0, 12.0, 0.1, 6);
        let mut s = settings(6000);
        s.beat_match = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&far)), &s);
        assert_eq!(plan.report.kind, TransitionKind::Crossfade);
        assert!(
            plan.report
                .note
                .as_deref()
                .unwrap()
                .contains("too far apart"),
            "{:?}",
            plan.report
        );
        assert_eq!(
            plan.mix_frames,
            6 * RATE as usize,
            "fallback keeps the plain crossfade"
        );

        let mut rng = rand::rngs::StdRng::seed_from_u64(9);
        let noise: Vec<f64> = (0..RATE as usize * 12 * 2)
            .map(|_| (rng.random::<f64>() - 0.5) * 0.4)
            .collect();
        let plan = plan_transition(&clip(&tail), Some(&clip(&noise)), &s);
        assert_eq!(plan.report.kind, TransitionKind::Crossfade);
        assert!(plan.report.note.is_some());

        let plan = plan_transition(&clip(&tail), None, &s);
        assert!(plan
            .report
            .note
            .as_deref()
            .unwrap()
            .contains("decoded ahead"));
    }

    #[test]
    fn hold_and_head_sizes_follow_the_toggles() {
        let mut s = settings(6000);
        assert_eq!((extra_hold_ms(&s), head_seconds(&s)), (0, 0.0));
        s.trim_silence = true;
        assert!(extra_hold_ms(&s) > 0 && head_seconds(&s) > MAX_LEAD_TRIM_S);
        s.trim_silence = false;
        s.style = TransitionStyle::Blend;
        // Room for the longest crossfade plus the largest cut.
        assert!(extra_hold_ms(&s) as f64 >= MAX_CUT_OUT_S * 1000.0);
        assert!(head_seconds(&s) >= MAX_CUT_IN_S + 12.0);
    }

    /// A stereo 220 Hz + 3 kHz tone whose level follows `gain_db(t)`.
    pub(crate) fn tone(seconds: f64, gain_db: impl Fn(f64) -> f64) -> Vec<f64> {
        (0..(seconds * RATE as f64) as usize)
            .flat_map(|n| {
                let t = n as f64 / RATE as f64;
                let g = 0.3 * 10f64.powf(gain_db(t) / 20.0);
                let s = g
                    * (0.7 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                        + 0.3 * (2.0 * std::f64::consts::PI * 3000.0 * t).sin());
                [s, s]
            })
            .collect()
    }

    fn style(style: TransitionStyle, duration_ms: u32) -> CrossfadeSettings {
        CrossfadeSettings {
            duration_ms,
            style,
            ..Default::default()
        }
    }

    fn secs(frames: usize) -> f64 {
        frames as f64 / RATE as f64
    }

    /// 10 s of body, then a 6 s fade of 40 dB, then 1 s of silence.
    fn fading_tail() -> Vec<f64> {
        let mut tail = tone(16.0, |t| {
            if t < 10.0 {
                0.0
            } else {
                -40.0 * (t - 10.0) / 6.0
            }
        });
        tail.extend(vec![0.0; 2 * RATE as usize]);
        tail
    }

    /// `intro_s` at −20 dB, then the body.
    pub(crate) fn slow_intro(intro_s: f64, seconds: f64) -> Vec<f64> {
        tone(seconds, |t| if t < intro_s { -20.0 } else { 0.0 })
    }

    #[test]
    fn quick_lands_once_the_fade_has_died_down() {
        let tail = fading_tail();
        let head = slow_intro(1.0, 8.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&head)),
            &style(TransitionStyle::Quick, 6000),
        );
        // −18 dB is 2.7 s into the fade (12.7 s): the 3 s overlap starts there,
        // never on top of the louder part of the fade (AM-D17).
        let start = secs(plan.preroll_frames);
        assert!(
            (12.4..=13.0).contains(&start),
            "overlap starts at {start:.2} s"
        );
        assert_eq!(plan.mix_frames, 3 * RATE as usize);
        assert_eq!(
            plan.shape,
            MixShape::Quick {
                attack: QUICK_ATTACK_S / 3.0
            }
        );
        assert!(plan.report.cut_out_ms < 500, "{:?}", plan.report);
        assert_eq!(plan.report.style, TransitionStyle::Quick);
    }

    #[test]
    fn quick_does_not_fade_in_a_cold_opening() {
        let tail = fading_tail();
        let head = tone(8.0, |_| 0.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&head)),
            &style(TransitionStyle::Quick, 6000),
        );
        let MixShape::Quick { attack } = plan.shape else {
            panic!("{:?}", plan.shape)
        };
        assert!(
            (attack - QUICK_COLD_ATTACK_S / 3.0).abs() < 1e-9,
            "{attack}"
        );
        assert!(plan.report.note.as_deref().unwrap().contains("opens loud"));
    }

    #[test]
    fn quick_on_a_hard_stop_overlaps_the_last_moment() {
        // Full level to the very end, then silence.
        let mut tail = tone(12.0, |_| 0.0);
        tail.extend(vec![0.0; RATE as usize]);
        let plan = plan_transition(&clip(&tail), None, &style(TransitionStyle::Quick, 4000));
        assert_eq!(secs(plan.preroll_frames + plan.mix_frames), 12.0);
        assert_eq!(secs(plan.mix_frames), 1.5);
        // Never longer than the crossfade setting.
        let plan = plan_transition(&clip(&tail), None, &style(TransitionStyle::Quick, 1000));
        assert_eq!(secs(plan.mix_frames), 1.0);
    }

    #[test]
    fn blend_cuts_the_fade_and_skips_a_slow_intro() {
        let tail = fading_tail();
        let head = slow_intro(10.0, 18.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&head)),
            &style(TransitionStyle::Blend, 6000),
        );
        // −4 dB is 0.6 s into the fade: the overlap ends there.
        let end = secs(plan.preroll_frames + plan.mix_frames);
        assert!((10.3..=11.0).contains(&end), "overlap ends at {end:.2} s");
        assert_eq!(secs(plan.mix_frames), 6.0);
        assert!(plan.report.cut_out_ms > 5_000, "{:?}", plan.report);
        // The intro reaches its body (10 s) as the 6 s overlap ends: 4 s skipped.
        let skip = secs(plan.incoming_skip_frames);
        assert!((3.6..=4.4).contains(&skip), "incoming skip {skip:.2} s");
        assert_eq!(plan.report.cut_in_ms, ms(plan.incoming_skip_frames, RATE));
        let MixShape::BassSwap {
            swap_start,
            swap_end,
        } = plan.shape
        else {
            panic!("{:?}", plan.shape);
        };
        assert!(swap_start < 0.5 && swap_end > 0.5 && swap_end - swap_start < 0.1);
    }

    #[test]
    fn blend_caps_how_much_it_cuts() {
        // A 20 s fade starting 2 s in: the cut stops at 12 s of audible ending.
        let tail = tone(22.0, |t| {
            if t < 2.0 {
                0.0
            } else {
                -40.0 * (t - 2.0) / 20.0
            }
        });
        let intro = slow_intro(30.0, 20.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&intro)),
            &style(TransitionStyle::Blend, 6000),
        );
        assert!(
            (secs(plan.preroll_frames + plan.mix_frames) - 10.0).abs() < 0.01,
            "{plan:?}"
        );
        // An opening that never gets louder has nothing to skip.
        assert_eq!(plan.report.cut_in_ms, 0);
    }

    /// The band drops out and a vocal carries the last 5 s at −10 dB, then
    /// stops: a sparse ending (AM-D15), kept whole and crossed full band, with
    /// the louder next track riding in under it (AM-D14).
    #[test]
    fn blend_keeps_a_sparse_ending() {
        let mut tail = tone(17.0, |t| if t < 12.0 { 0.0 } else { -10.0 });
        tail.extend(vec![0.0; RATE as usize]);
        let head = tone(10.0, |_| 0.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&head)),
            &style(TransitionStyle::Blend, 6000),
        );
        let end = secs(plan.preroll_frames + plan.mix_frames);
        assert!(
            end > 16.5,
            "overlap ends at {end:.2} s: the sparse ending was cut"
        );
        assert_eq!(plan.shape, MixShape::EqualPower);
        assert!(
            plan.report.note.as_deref().unwrap().contains("sparse"),
            "{:?}",
            plan.report
        );
        assert!(
            plan.ride_db <= -5.0 && plan.ride_db >= -RIDE_MAX_DB,
            "{plan:?}"
        );
        assert!(secs(plan.ride_frames) > secs(plan.mix_frames) + RIDE_RECOVER_S - 0.01);
    }

    fn auto(tail: &[f64], head: &[f64]) -> TransitionPlan {
        plan_transition(
            &clip(tail),
            Some(&clip(head)),
            &style(TransitionStyle::Auto, 6000),
        )
    }

    /// Auto's rules (AM-D18), one per kind of ending.
    #[test]
    fn auto_picks_a_style_per_pair() {
        let loud = tone(10.0, |_| 0.0);
        // A 6 s fade declines ~5.4 s before going silent: short, so Quick.
        let plan = auto(&fading_tail(), &loud);
        assert_eq!(
            plan.report.style,
            TransitionStyle::Quick,
            "{:?}",
            plan.report
        );
        assert_eq!(plan.report.auto_reason.as_deref(), Some("short fade-out"));
        let f = plan.report.features.as_ref().unwrap();
        assert_eq!(f.ending, EndingKind::FadeOut);
        assert!(f.cold_open && f.trailing_silence_s > 0.9, "{f:?}");
        // A 20 s fade is cut by Blend.
        let long = tone(22.0, |t| {
            if t < 2.0 {
                0.0
            } else {
                -40.0 * (t - 2.0) / 20.0
            }
        });
        let plan = auto(&long, &loud);
        assert_eq!(
            plan.report.style,
            TransitionStyle::Blend,
            "{:?}",
            plan.report
        );
        // A hard stop into a slow intro: the intro rises under the end.
        let mut hard = tone(12.0, |_| 0.0);
        hard.extend(vec![0.0; RATE as usize]);
        let plan = auto(&hard, &slow_intro(4.0, 10.0));
        assert_eq!(
            plan.report.style,
            TransitionStyle::Classic,
            "{:?}",
            plan.report
        );
        assert_eq!(
            plan.report.features.as_ref().unwrap().ending,
            EndingKind::HardStop
        );
        // ... into a loud opening: Quick.
        assert_eq!(auto(&hard, &loud).report.style, TransitionStyle::Quick);
        // A sparse ending finishes first.
        let mut sparse = tone(17.0, |t| if t < 12.0 { 0.0 } else { -10.0 });
        sparse.extend(vec![0.0; RATE as usize]);
        let plan = auto(&sparse, &loud);
        assert_eq!(
            plan.report.auto_reason.as_deref(),
            Some("sparse ending: let it finish")
        );
    }

    /// No silence at the join, full level into a loud opening: a continuous
    /// recording plays gapless, the whole tail before the next track.
    #[test]
    fn auto_plays_a_continuous_recording_gapless() {
        let tail = tone(12.0, |_| 0.0);
        let plan = auto(&tail, &tone(10.0, |_| 0.0));
        assert_eq!(
            plan.report.kind,
            TransitionKind::Gapless,
            "{:?}",
            plan.report
        );
        assert_eq!(
            (
                plan.preroll_frames,
                plan.mix_frames,
                plan.incoming_skip_frames
            ),
            (tail.len() / 2, 0, 0)
        );
        assert_eq!(
            plan.report.auto_reason.as_deref(),
            Some("continuous recording")
        );
    }

    /// Every AutoMix style carries the measurements for the log; Classic with
    /// every toggle off (the Track 7 path) does not measure anything.
    #[test]
    fn features_ride_along_with_automix_plans() {
        let head = tone(10.0, |_| 0.0);
        let blend = plan_transition(
            &clip(&fading_tail()),
            Some(&clip(&head)),
            &style(TransitionStyle::Blend, 6000),
        );
        assert!(blend.report.features.is_some());
        let classic = plan_transition(&clip(&fading_tail()), Some(&clip(&head)), &settings(6000));
        assert!(classic.report.features.is_none());
    }

    /// A steady fade is still a fade, however slow down to the threshold.
    #[test]
    fn a_slow_fade_is_not_sparse() {
        let tail = tone(20.0, |t| if t < 8.0 { 0.0 } else { -2.5 * (t - 8.0) });
        let e = ending(&clip(&tail)).unwrap();
        assert!(!e.sparse, "{e:?}");
        let held = tone(16.0, |t| if t < 8.0 { 0.0 } else { -9.0 });
        assert!(ending(&clip(&held)).unwrap().sparse);
    }

    /// Matched levels need no ride.
    #[test]
    fn blend_does_not_ride_matched_levels() {
        let tail = fading_tail();
        let head = tone(10.0, |_| 0.0);
        let plan = plan_transition(
            &clip(&tail),
            Some(&clip(&head)),
            &style(TransitionStyle::Blend, 6000),
        );
        assert_eq!((plan.ride_db, plan.ride_frames), (0.0, 0), "{plan:?}");
        assert_eq!(plan.report.ride_db, 0.0);
    }

    #[test]
    fn blend_beat_matches_and_swaps_on_the_centre_beat() {
        let tail = drums(128.0, 24.0, 0.12, 11);
        let head = drums(127.0, 16.0, 0.40, 12);
        let mut s = style(TransitionStyle::Blend, 6000);
        s.beat_match = true;
        let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &s);
        assert_eq!(
            plan.report.kind,
            TransitionKind::BeatMatched,
            "{:?}",
            plan.report
        );
        let MixShape::BassSwap {
            swap_start,
            swap_end,
        } = plan.shape
        else {
            panic!("{:?}", plan.shape);
        };
        assert!(swap_start > 0.2 && swap_end < 0.8, "{:?}", plan.shape);
        assert!(aligned_error(128.0, 0.12, 127.0, 0.40, &plan) < 0.015);
    }

    /// The pairs the sweep below plans: every kind of material the tests
    /// above use, plus short and silent edges. `beats` pairs also run with
    /// beat matching on (the others have no grid worth the time).
    /// A named tail, its optional head, and whether to beat-match it.
    pub(crate) type Pair = (&'static str, Vec<f64>, Option<Vec<f64>>, bool);

    pub(crate) fn sweep_pairs() -> Vec<Pair> {
        let loud = tone(10.0, |_| 0.0);
        let mut hard = tone(12.0, |_| 0.0);
        hard.extend(vec![0.0; RATE as usize]);
        let mut sparse = tone(17.0, |t| if t < 12.0 { 0.0 } else { -10.0 });
        sparse.extend(vec![0.0; RATE as usize]);
        let long_fade = tone(22.0, |t| {
            if t < 2.0 {
                0.0
            } else {
                -40.0 * (t - 2.0) / 20.0
            }
        });
        let mut padded = vec![0.3; 2 * RATE as usize * 10];
        padded.extend(vec![0.0; 2 * RATE as usize * 2]);
        let mut late_head = vec![0.0; 2 * RATE as usize * 6];
        late_head.extend(vec![0.3; 2 * RATE as usize]);
        let mut rng = rand::rngs::StdRng::seed_from_u64(9);
        let noise: Vec<f64> = (0..RATE as usize * 12 * 2)
            .map(|_| (rng.random::<f64>() - 0.5) * 0.4)
            .collect();
        let quiet_loud = (tone(8.0, |_| -18.0), tone(8.0, |_| 0.0));
        vec![
            ("fade into loud", fading_tail(), Some(loud.clone()), false),
            (
                "fade into intro",
                fading_tail(),
                Some(slow_intro(1.0, 8.0)),
                false,
            ),
            (
                "fade into long intro",
                fading_tail(),
                Some(slow_intro(10.0, 18.0)),
                false,
            ),
            ("long fade", long_fade.clone(), Some(loud.clone()), false),
            (
                "long fade into endless intro",
                long_fade,
                Some(slow_intro(30.0, 20.0)),
                false,
            ),
            (
                "hard stop into loud",
                hard.clone(),
                Some(loud.clone()),
                false,
            ),
            (
                "hard stop into intro",
                hard.clone(),
                Some(slow_intro(4.0, 10.0)),
                false,
            ),
            ("hard stop, no head", hard, None, false),
            ("sparse", sparse, Some(loud.clone()), false),
            ("continuous", tone(12.0, |_| 0.0), Some(loud.clone()), false),
            ("padded", padded, Some(late_head.clone()), false),
            (
                "flat into late",
                vec![0.3; 2 * RATE as usize * 8],
                Some(late_head),
                false,
            ),
            ("short", vec![0.3; 2 * RATE as usize * 3], None, false),
            (
                "silent",
                vec![0.0; 2 * RATE as usize * 4],
                Some(vec![0.0; 2 * RATE as usize * 4]),
                false,
            ),
            ("quiet into loud", quiet_loud.0, Some(quiet_loud.1), false),
            (
                "drums near",
                drums(128.0, 16.0, 0.12, 1),
                Some(drums(127.0, 12.0, 0.40, 2)),
                true,
            ),
            (
                "drums octave",
                drums(140.0, 16.0, 0.05, 3),
                Some(drums(70.0, 12.0, 0.20, 4)),
                true,
            ),
            (
                "drums far",
                drums(128.0, 16.0, 0.1, 5),
                Some(drums(100.0, 12.0, 0.1, 6)),
                true,
            ),
            (
                "drums into noise",
                drums(128.0, 16.0, 0.1, 5),
                Some(noise),
                true,
            ),
            (
                "drums long",
                drums(128.0, 24.0, 0.12, 11),
                Some(drums(127.0, 16.0, 0.40, 12)),
                true,
            ),
            (
                "band",
                band(150.0, 16.0, 0.2, 0.35, 190),
                Some(band(150.0, 12.0, 0.3, 0.3, 191)),
                true,
            ),
            ("drums, no head", drums(128.0, 16.0, 0.1, 5), None, true),
        ]
    }

    /// Every combination of style and toggle the sweep plans with.
    pub(crate) fn sweep_settings(beats: bool) -> Vec<CrossfadeSettings> {
        let mut all = Vec::new();
        for style_ in [
            TransitionStyle::Classic,
            TransitionStyle::Quick,
            TransitionStyle::Blend,
            TransitionStyle::Auto,
        ] {
            for duration_ms in [1000, 4000, 6000, 12_000] {
                for trim_silence in [false, true] {
                    for beat_match in [false, true] {
                        if beat_match && (!beats || duration_ms == 1000) {
                            continue;
                        }
                        all.push(CrossfadeSettings {
                            duration_ms,
                            trim_silence,
                            beat_match,
                            style: style_,
                            ..Default::default()
                        });
                    }
                }
            }
        }
        all
    }

    /// Field-for-field equality with the pre-split planner's plan.
    fn assert_same_as_v1(
        new: &TransitionPlan,
        old: &crate::automix_v1::TransitionPlan,
        what: &str,
    ) {
        assert_eq!(new.preroll_frames, old.preroll_frames, "{what}: preroll");
        assert_eq!(new.mix_frames, old.mix_frames, "{what}: mix");
        assert_eq!(
            new.incoming_skip_frames, old.incoming_skip_frames,
            "{what}: skip"
        );
        assert_eq!(new.shape, old.shape, "{what}: shape");
        assert_eq!(new.ride_db.to_bits(), old.ride_db.to_bits(), "{what}: ride");
        assert_eq!(new.ride_frames, old.ride_frames, "{what}: ride frames");
        let mut report = serde_json::to_value(&new.report).unwrap();
        let fields = report.as_object_mut().unwrap();
        // Fields added after the split (which side was stored, and by how much
        // its length differed) are not in the old report; they must say "live".
        for added in ["stored_end", "stored_start"] {
            if let Some(value) = fields.remove(added) {
                assert_eq!(value, serde_json::Value::Bool(false), "{what}: {added}");
            }
        }
        assert_eq!(
            fields.remove("stored_length_diff_ms"),
            Some(serde_json::Value::Null),
            "{what}: stored_length_diff_ms"
        );
        // AutoMix2's block (added later still) is never set by AutoMix.
        assert_eq!(
            fields.remove("automix2"),
            Some(serde_json::Value::Null),
            "{what}: automix2"
        );
        assert_eq!(
            report,
            serde_json::to_value(&old.report).unwrap(),
            "{what}: report"
        );
        assert_eq!(
            format!("{:?}", new.report.features),
            format!("{:?}", old.report.features),
            "{what}: features"
        );
    }

    /// The measure/plan split changes nothing on the live path: every pair,
    /// style, toggle and length plans exactly as before it, with the head at
    /// the tail's rate and (6 s crossfades) at 48 kHz, so a mixed-up rate
    /// would show.
    #[test]
    fn live_plans_match_the_pre_split_planner() {
        let mut planned = 0;
        for (name, tail, head, beats) in sweep_pairs() {
            for head_rate in [RATE, 48_000] {
                for s in sweep_settings(beats) {
                    if head_rate != RATE && (head.is_none() || s.duration_ms != 6000) {
                        continue;
                    }
                    let what = format!("{name}, head at {head_rate} Hz, {s:?}");
                    let head_clip = head.as_deref().map(|samples| Clip {
                        samples,
                        channels: 2,
                        rate: head_rate,
                    });
                    let new = plan_transition(&clip(&tail), head_clip.as_ref(), &s);
                    let old_tail = crate::automix_v1::Clip {
                        samples: &tail,
                        channels: 2,
                        rate: RATE,
                    };
                    let old_head = head.as_deref().map(|h| crate::automix_v1::Clip {
                        samples: h,
                        channels: 2,
                        rate: head_rate,
                    });
                    let old = crate::automix_v1::plan_transition(&old_tail, old_head.as_ref(), &s);
                    assert_same_as_v1(&new, &old, &what);
                    planned += 1;
                }
            }
        }
        assert!(planned > 600, "{planned}");
    }

    #[test]
    fn render_places_the_overlap_between_context() {
        let tail = fading_tail();
        let head = slow_intro(1.0, 20.0);
        for style_ in [
            TransitionStyle::Classic,
            TransitionStyle::Quick,
            TransitionStyle::Blend,
        ] {
            let r = render_transition(&clip(&tail), &clip(&head), &style(style_, 6000));
            assert_eq!((r.rate, r.channels), (RATE, 2));
            assert!(!r.report.resampled);
            let overlap = r.overlap_end_ms - r.overlap_start_ms;
            assert_eq!(overlap, r.report.overlap_ms, "{style_:?}");
            // Up to 6 s of lead-in (less when the overlap starts early in the tail).
            let plan = plan_transition(&clip(&tail), Some(&clip(&head)), &style(style_, 6000));
            assert_eq!(
                r.overlap_start_ms,
                ms(plan.preroll_frames.min(6 * RATE as usize), RATE),
                "{style_:?}"
            );
            let total_ms = ms(r.samples.len() / 2, RATE);
            assert_eq!(total_ms, r.overlap_end_ms + 6_000, "{style_:?}");
            assert!(r.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }
        // A different incoming format renders in that format.
        let head48: Vec<f64> = slow_intro(1.0, 20.0);
        let head48 = Clip {
            samples: &head48,
            channels: 2,
            rate: 48_000,
        };
        let r = render_transition(&clip(&tail), &head48, &style(TransitionStyle::Blend, 6000));
        assert_eq!(r.rate, 48_000);
        assert!(r.report.resampled);
    }
}
