//! The scorecard (AM2-D9, spec §8): measures of a rendered transition on the
//! axes meter, timbre, pitch, volume and abruptness (Medina-Gray), plus
//! vocals, content, energy holes, clipping and stretch. Each term comes from a
//! published result (research notes §4.2) and is reported on its own, so a
//! verdict can always be traced to a cause; `composite` folds them into one
//! number whose weights are later fitted to the owner's blind ratings.
//!
//! Input: the outgoing deck, the incoming deck and the mix, each as heard
//! (after every gain, EQ and stretch), interleaved at one rate and aligned on
//! one timeline, plus where the overlap lies and the two body loudnesses.

use serde::{Deserialize, Serialize};

use super::signal::{
    decimation_factor, flux, log_mag, lufs, Decimator, KWeighting, SpectralMaps, Stft, HOP,
};

/// Short-term (EBU R128) and momentary windows, and the curve step.
const SHORT_TERM_S: f64 = 3.0;
const MOMENTARY_S: f64 = 0.4;
pub const CURVE_STEP_S: f64 = 0.1;
/// Seconds before and after the overlap the volume terms look at.
const GUARD_S: f64 = 3.0;
/// Both decks count as sounding together within this level difference (dB).
const TOGETHER_DB: f64 = 12.0;
/// An energy hole: momentary loudness this far under both bodies (LU).
const HOLE_LU: f64 = 10.0;
/// Two basses: both low bands within this of each other (dB) and not far
/// under the louder one's typical low level.
const BASS_PAIR_DB: f64 = 6.0;
const LOW_HZ: f64 = 150.0;
/// Onset pairing: aligned within ±10 ms, a flam 10–60 ms apart.
const ALIGNED_S: f64 = 0.010;
const FLAM_S: f64 = 0.060;
/// Roughness frames.
const ROUGH_FRAME_S: f64 = 0.125;
/// Novelty: features every 100 ms, checkerboard half-width 3 s.
const NOVELTY_HALF_S: f64 = 3.0;

/// The measures of one rendered transition. Lower is smoother for every
/// term except `composite` (0–100, higher is smoother).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    /// Largest short-term loudness dip under, and bump over, the line from
    /// the outgoing body to the incoming body (LU, ≥ 0).
    pub loud_dip_lu: f64,
    pub loud_bump_lu: f64,
    /// Seconds the momentary loudness sits `HOLE_LU` under both bodies.
    pub energy_hole_s: f64,
    /// Seconds both decks carry bass at comparable levels.
    pub low_clash_s: f64,
    /// Median offset of paired onsets between the decks (ms), and the share
    /// of strong onsets with a partner 10–60 ms away (flams), while both decks
    /// sound together. `None` when too few onsets overlap to judge.
    pub beat_phase_ms: Option<f64>,
    pub flam: Option<f64>,
    /// Mean cross-roughness between the decks while both sound (Sethares /
    /// Plomp–Levelt over the strongest partials), relative to the decks'
    /// own roughness: > 0 means the overlap is rougher than either track.
    pub roughness_x: f64,
    /// Seconds both decks sing (when vocal activity is known).
    pub vocal_clash_s: f64,
    /// Novelty peak at the transition over the 95th percentile of the
    /// render's novelty elsewhere (≤ 1: no bigger a change than the songs'
    /// own largest changes in the context).
    pub novelty_ratio: f64,
    /// Mean jerk of the MFCC trajectory over the transition relative to the
    /// rest of the render (1 ≈ as smooth as the songs themselves).
    pub jerk_ratio: f64,
    /// Share of samples at full scale inside the overlap.
    pub clip_share: f64,
    /// Body seconds dropped from either track.
    pub cut_s: f64,
    /// Ishizaki discomfort × seconds stretched.
    pub stretch_cost: f64,
    /// 0–100 (higher is smoother).
    pub composite: f64,
}

/// What `score` measures.
pub struct ScoreInput<'a> {
    pub rate: u32,
    pub channels: usize,
    /// Interleaved, normalized, equal lengths, one timeline.
    pub out_deck: &'a [f32],
    pub in_deck: &'a [f32],
    pub mix: &'a [f32],
    /// Overlap start and end on the timeline, seconds.
    pub overlap: (f64, f64),
    /// Body loudness of each track near the transition (dB, as `TrackMap`
    /// loudness: K-weighted mono counted as stereo).
    pub out_body_db: f64,
    pub in_body_db: f64,
    /// Vocal activity of each deck as heard (probability × deck gain), one
    /// value per `CURVE_STEP_S` from 0; `None` when unknown.
    pub vocals: Option<(&'a [f32], &'a [f32])>,
    pub cut_s: f64,
    pub stretch_cost: f64,
}

/// The hand-set composite (before calibration): each term is divided by its
/// "clearly bad" level and capped at twice that, then weighted.
const SCALE: [(f64, f64); 12] = [
    (1.0, 6.0),  // loud_dip_lu
    (0.8, 4.0),  // loud_bump_lu
    (1.0, 1.0),  // energy_hole_s
    (0.8, 4.0),  // low_clash_s
    (0.8, 0.5),  // flam
    (0.6, 0.15), // roughness_x
    (1.0, 2.0),  // vocal_clash_s
    (0.8, 2.0),  // novelty_ratio (excess over 1)
    (0.4, 1.0),  // jerk_ratio (excess over 1)
    (0.6, 0.01), // clip_share
    (0.5, 20.0), // cut_s
    (0.4, 4.0),  // stretch_cost
];

/// Largest loudness dip or bump counted (beyond it the energy-hole term
/// says what happened).
const LOUD_CAP_LU: f64 = 20.0;

impl Scorecard {
    /// The terms in `SCALE` order, as penalties (0 = smooth).
    pub fn penalties(&self) -> [f64; 12] {
        [
            self.loud_dip_lu,
            self.loud_bump_lu,
            self.energy_hole_s,
            self.low_clash_s,
            self.flam.unwrap_or(0.0),
            self.roughness_x.max(0.0),
            self.vocal_clash_s,
            (self.novelty_ratio - 1.0).max(0.0),
            (self.jerk_ratio - 1.0).max(0.0),
            self.clip_share,
            self.cut_s,
            self.stretch_cost,
        ]
    }

    /// The hand-set composite, 0–100: with P the weighted mean of the capped
    /// relative penalties, `100 · exp(−1.5 · P)` (P = 1, everything clearly
    /// bad, reads ~22; P = 0.33 reads ~61).
    pub fn hand_composite(&self) -> f64 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for (t, (w, bad)) in self.penalties().iter().zip(SCALE) {
            sum += w * (t / bad).min(2.0);
            weight += w;
        }
        100.0 * (-1.5 * sum / weight).exp()
    }
}

/// Mono analysis-rate copy of an interleaved signal.
pub(crate) fn mono_at_analysis_rate(x: &[f32], channels: usize, rate: u32) -> (Vec<f32>, f64) {
    let factor = decimation_factor(rate);
    let mut d = Decimator::new(factor);
    let mono: Vec<f32> = x
        .chunks_exact(channels.max(1))
        .map(|f| f.iter().sum::<f32>() / channels.max(1) as f32)
        .collect();
    let mut out = Vec::with_capacity(mono.len() / factor as usize + 1);
    d.push(&mono, &mut out);
    d.finish(&mut out);
    (out, (rate / factor) as f64)
}

/// K-weighted mean square per `CURVE_STEP_S`, as prefix sums for windows.
fn kw_prefix(mono: &[f32], rate: f64) -> Vec<f64> {
    let mut k = KWeighting::new(rate);
    let mut prefix = Vec::with_capacity(mono.len() + 1);
    let mut acc = 0.0;
    prefix.push(0.0);
    for &s in mono {
        let y = k.process(s as f64);
        acc += y * y;
        prefix.push(acc);
    }
    prefix
}

fn window_db(prefix: &[f64], rate: f64, centre: f64, width: f64) -> f64 {
    let n = prefix.len() - 1;
    let a = (((centre - width / 2.0) * rate).round().max(0.0) as usize).min(n);
    let b = (((centre + width / 2.0) * rate).round().max(0.0) as usize).min(n);
    if b <= a {
        return -120.0;
    }
    lufs(2.0 * (prefix[b] - prefix[a]) / (b - a) as f64)
}

/// Low-band (< `LOW_HZ`) power per STFT frame.
fn low_band_curve(mono: &[f32], rate: f64) -> Vec<f32> {
    let mut stft = Stft::new();
    let hi = ((LOW_HZ / rate) * super::signal::FFT_SIZE as f64).ceil() as usize;
    let mut p = Vec::new();
    (0..Stft::frames(mono.len()))
        .map(|f| {
            stft.power(mono, f, &mut p);
            p[1..hi.min(p.len())].iter().sum()
        })
        .collect()
}

/// Onset times (seconds) from a fine spectral flux (1024-point frames, hop
/// 128) with a moving-median threshold.
fn onsets(mono: &[f32], rate: f64) -> Vec<(f64, f32)> {
    use rustfft::num_complex::Complex;
    use rustfft::FftPlanner;
    const N: usize = 1024;
    const H: usize = 128;
    let fft = FftPlanner::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()) as f32)
        .collect();
    let frames = mono.len() / H;
    let mut prev: Vec<f32> = Vec::new();
    let mut cur = Vec::new();
    let mut buf = vec![Complex::<f32>::default(); N];
    let mut env = Vec::with_capacity(frames);
    for f in 0..frames {
        let start = (f * H) as isize - (N / 2) as isize;
        for (k, slot) in buf.iter_mut().enumerate() {
            let i = start + k as isize;
            let s = if i >= 0 && (i as usize) < mono.len() {
                mono[i as usize]
            } else {
                0.0
            };
            *slot = Complex::new(s * window[k], 0.0);
        }
        fft.process(&mut buf);
        let power: Vec<f32> = buf[..N / 2 + 1].iter().map(|c| c.norm_sqr()).collect();
        log_mag(&power, &mut cur);
        env.push(if prev.is_empty() {
            0.0
        } else {
            flux(&prev, &cur)
        });
        std::mem::swap(&mut prev, &mut cur);
    }
    // Peaks above a moving median (±0.25 s) by a margin, at least 50 ms apart.
    let half = ((0.25 * rate) / H as f64) as usize;
    let gap = ((0.05 * rate) / H as f64).max(1.0) as usize;
    let mut out: Vec<(f64, f32)> = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..env.len().saturating_sub(1) {
        if env[i] < env[i - 1] || env[i] < env[i + 1] {
            continue;
        }
        let lo = i.saturating_sub(half);
        let hi = (i + half + 1).min(env.len());
        let mut win: Vec<f32> = env[lo..hi].to_vec();
        win.sort_by(|a, b| a.total_cmp(b));
        let med = win[win.len() / 2];
        let max = *win.last().unwrap_or(&0.0);
        if env[i] < med + 0.3 * (max - med).max(1e-6) || env[i] <= 1e-6 {
            continue;
        }
        if last.is_some_and(|l| i - l < gap) {
            continue;
        }
        last = Some(i);
        out.push(((i * H) as f64 / rate, env[i]));
    }
    out
}

/// Sethares' dissonance of two partials (amplitudes linear).
fn dissonance(f1: f64, a1: f64, f2: f64, a2: f64) -> f64 {
    let (lo, hi) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
    let s = 0.24 / (0.0207 * lo + 18.96);
    let x = s * (hi - lo);
    a1.min(a2) * ((-3.51 * x).exp() - (-5.75 * x).exp())
}

/// Roughness between two partial sets, normalised by their amplitude.
fn roughness(a: &[(f32, f32)], b: &[(f32, f32)]) -> f64 {
    let sa: f64 = a.iter().map(|p| p.1 as f64).sum();
    let sb: f64 = b.iter().map(|p| p.1 as f64).sum();
    if sa <= 1e-12 || sb <= 1e-12 {
        return 0.0;
    }
    let mut d = 0.0;
    for &(f1, a1) in a {
        for &(f2, a2) in b {
            d += dissonance(f1 as f64, a1 as f64 / sa, f2 as f64, a2 as f64 / sb);
        }
    }
    d
}

/// Cross-roughness of two partial sets (for the planner's predictions).
pub(crate) fn dissonance_sets(a: &[(f32, f32)], b: &[(f32, f32)]) -> f64 {
    roughness(a, b)
}

/// A partial set's own roughness (for the planner's predictions).
pub(crate) fn own_dissonance(a: &[(f32, f32)]) -> f64 {
    self_roughness(a)
}

fn self_roughness(a: &[(f32, f32)]) -> f64 {
    let s: f64 = a.iter().map(|p| p.1 as f64).sum();
    if s <= 1e-12 {
        return 0.0;
    }
    let mut d = 0.0;
    for (i, &(f1, a1)) in a.iter().enumerate() {
        for &(f2, a2) in &a[i + 1..] {
            d += dissonance(f1 as f64, a1 as f64 / s, f2 as f64, a2 as f64 / s);
        }
    }
    d
}

/// Mean power spectrum of a window, for roughness frames.
fn window_power(stft: &mut Stft, mono: &[f32], rate: f64, from: f64, to: f64) -> Vec<f32> {
    let f0 = ((from * rate) / HOP as f64).floor().max(0.0) as usize;
    let f1 = ((to * rate) / HOP as f64).ceil() as usize;
    let mut acc: Vec<f64> = Vec::new();
    let mut p = Vec::new();
    let mut n = 0;
    for f in f0..f1.min(Stft::frames(mono.len())) {
        stft.power(mono, f, &mut p);
        if acc.is_empty() {
            acc = vec![0.0; p.len()];
        }
        for (a, &v) in acc.iter_mut().zip(&p) {
            *a += v as f64;
        }
        n += 1;
    }
    acc.iter().map(|&a| (a / n.max(1) as f64) as f32).collect()
}

/// MFCC + chroma per `CURVE_STEP_S` for novelty and jerk.
fn timbre_frames(mono: &[f32], rate: f64) -> Vec<Vec<f32>> {
    let maps = SpectralMaps::new(rate);
    let mut stft = Stft::new();
    let duration = mono.len() as f64 / rate;
    let steps = (duration / CURVE_STEP_S) as usize;
    (0..steps)
        .map(|k| {
            let t = k as f64 * CURVE_STEP_S;
            let p = window_power(&mut stft, mono, rate, t, t + CURVE_STEP_S);
            if p.is_empty() {
                return vec![0.0; 13 + 12];
            }
            let mut v: Vec<f32> = maps.mfcc(&p).to_vec();
            // Chroma weighted so both halves matter alike.
            v.extend(maps.chroma(&p).iter().map(|c| c * 20.0));
            v
        })
        .collect()
}

fn cosine_distance(a: &[f32], b: &[f32]) -> f64 {
    let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
    for (&x, &y) in a.iter().zip(b) {
        ab += x as f64 * y as f64;
        aa += x as f64 * x as f64;
        bb += y as f64 * y as f64;
    }
    if aa <= 1e-12 || bb <= 1e-12 {
        return 1.0;
    }
    1.0 - ab / (aa.sqrt() * bb.sqrt())
}

/// Foote novelty with a Gaussian-tapered checkerboard kernel.
fn novelty(frames: &[Vec<f32>], half: usize) -> Vec<f64> {
    let n = frames.len();
    let mut out = vec![0.0; n];
    if n < 2 * half + 1 || half == 0 {
        return out;
    }
    let sigma = half as f64 / 2.0;
    for (c, slot) in out.iter_mut().enumerate().take(n - half).skip(half) {
        let mut acc = 0.0;
        let mut norm = 0.0;
        for i in 0..half {
            for j in 0..half {
                let w = (-((i * i + j * j) as f64) / (2.0 * sigma * sigma)).exp();
                // Across the centre: past vs future (dissimilar = novelty).
                let cross = cosine_distance(&frames[c - 1 - i], &frames[c + j]);
                // Within each side: self-similarity (similar = novelty).
                let past = cosine_distance(&frames[c - 1 - i], &frames[(c - 1).saturating_sub(j)]);
                let future = cosine_distance(&frames[c + i], &frames[(c + j).min(n - 1)]);
                acc += w * (2.0 * cross - past - future);
                norm += w;
            }
        }
        *slot = acc / norm.max(1e-12);
    }
    out
}

fn median_mad(values: &[f64]) -> (f64, f64) {
    if values.is_empty() {
        return (0.0, 1.0);
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let med = v[v.len() / 2];
    let mut dev: Vec<f64> = v.iter().map(|x| (x - med).abs()).collect();
    dev.sort_by(|a, b| a.total_cmp(b));
    (med, (dev[dev.len() / 2] * 1.4826).max(1e-6))
}

/// Measure one rendered transition.
pub fn score(input: &ScoreInput) -> Scorecard {
    let ch = input.channels.max(1);
    let (mix, arate) = mono_at_analysis_rate(input.mix, ch, input.rate);
    let (out_m, _) = mono_at_analysis_rate(input.out_deck, ch, input.rate);
    let (in_m, _) = mono_at_analysis_rate(input.in_deck, ch, input.rate);
    let duration = mix.len() as f64 / arate;
    let (o0, o1) = input.overlap;
    let win_from = (o0 - GUARD_S).max(0.0);
    let win_to = (o1 + GUARD_S).min(duration);

    // Volume: short-term loudness against the line between the bodies.
    let kmix = kw_prefix(&mix, arate);
    let kout = kw_prefix(&out_m, arate);
    let kin = kw_prefix(&in_m, arate);
    let (mut dip, mut bump, mut hole) = (0.0f64, 0.0f64, 0.0f64);
    let floor = input.out_body_db.min(input.in_body_db) - HOLE_LU;
    let mut t = win_from;
    while t <= win_to {
        let frac = ((t - o0) / (o1 - o0).max(1e-3)).clamp(0.0, 1.0);
        let reference = input.out_body_db + frac * (input.in_body_db - input.out_body_db);
        let st = window_db(&kmix, arate, t, SHORT_TERM_S);
        dip = dip.max(reference - st);
        bump = bump.max(st - reference);
        if window_db(&kmix, arate, t, MOMENTARY_S) < floor {
            hole += CURVE_STEP_S;
        }
        t += CURVE_STEP_S;
    }

    // Steps where both decks sound together (within TOGETHER_DB).
    let together = |t: f64| -> bool {
        let a = window_db(&kout, arate, t, MOMENTARY_S);
        let b = window_db(&kin, arate, t, MOMENTARY_S);
        a > -60.0 && b > -60.0 && (a - b).abs() <= TOGETHER_DB
    };

    // Two basses.
    let low_out = low_band_curve(&out_m, arate);
    let low_in = low_band_curve(&in_m, arate);
    let frame_s = HOP as f64 / arate;
    let ref_low = {
        let mut v: Vec<f32> = low_out
            .iter()
            .chain(&low_in)
            .copied()
            .filter(|&p| p > 0.0)
            .collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() * 3 / 4).copied().unwrap_or(0.0).max(1e-12)
    };
    let mut low_clash = 0.0;
    for (f, (&a, &b)) in low_out.iter().zip(&low_in).enumerate() {
        let t = f as f64 * frame_s;
        if t < o0 || t > o1 {
            continue;
        }
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let pair = 10.0 * ((hi + 1e-20) / (lo + 1e-20)).log10() <= BASS_PAIR_DB as f32;
        let strong = lo > ref_low * 0.1; // within 10 dB of the typical low
        if pair && strong {
            low_clash += frame_s;
        }
    }

    // Meter: onsets of each deck while both sound together.
    let on_out: Vec<(f64, f32)> = onsets(&out_m, arate)
        .into_iter()
        .filter(|&(t, _)| t >= o0 && t <= o1 && together(t))
        .collect();
    let on_in: Vec<f64> = onsets(&in_m, arate)
        .into_iter()
        .filter(|&(t, _)| t >= o0 - FLAM_S && t <= o1 + FLAM_S)
        .map(|(t, _)| t)
        .collect();
    let (beat_phase_ms, flam) = if on_out.len() >= 6 && on_in.len() >= 6 {
        let mut offsets = Vec::new();
        let mut flams = 0usize;
        for &(t, _) in &on_out {
            let i = on_in.partition_point(|&x| x < t);
            let near = [i.wrapping_sub(1), i]
                .into_iter()
                .filter(|&j| j < on_in.len())
                .map(|j| (on_in[j] - t).abs())
                .fold(f64::INFINITY, f64::min);
            if near <= ALIGNED_S {
                offsets.push(near);
            } else if near <= FLAM_S {
                offsets.push(near);
                flams += 1;
            }
        }
        offsets.sort_by(|a, b| a.total_cmp(b));
        let med = offsets.get(offsets.len() / 2).copied();
        (
            med.map(|m| m * 1000.0),
            Some(flams as f64 / on_out.len() as f64),
        )
    } else {
        (None, None)
    };

    // Pitch: cross-roughness vs own roughness, frames where both sound.
    let maps = SpectralMaps::new(arate);
    let mut stft = Stft::new();
    let (mut rx_sum, mut rx_n) = (0.0, 0usize);
    let mut t = o0;
    while t + ROUGH_FRAME_S <= o1 {
        let c = t + ROUGH_FRAME_S / 2.0;
        if together(c) {
            let pa = maps.peaks(&window_power(
                &mut stft,
                &out_m,
                arate,
                t,
                t + ROUGH_FRAME_S,
            ));
            let pb = maps.peaks(&window_power(&mut stft, &in_m, arate, t, t + ROUGH_FRAME_S));
            if !pa.is_empty() && !pb.is_empty() {
                let own = 0.5 * (self_roughness(&pa) + self_roughness(&pb));
                rx_sum += roughness(&pa, &pb) - own;
                rx_n += 1;
            }
        }
        t += ROUGH_FRAME_S;
    }
    let roughness_x = if rx_n > 0 { rx_sum / rx_n as f64 } else { 0.0 };

    // Vocals.
    let vocal_clash_s = input.vocals.map_or(0.0, |(a, b)| {
        a.iter()
            .zip(b)
            .enumerate()
            .filter(|(k, (&va, &vb))| {
                let t = *k as f64 * CURVE_STEP_S;
                t >= o0 && t <= o1 && va > 0.5 && vb > 0.5
            })
            .count() as f64
            * CURVE_STEP_S
    });

    // Abruptness: novelty and timbre jerk over the whole render.
    let frames = timbre_frames(&mix, arate);
    let half = (NOVELTY_HALF_S / CURVE_STEP_S) as usize;
    let nov = novelty(&frames, half);
    let in_transition = |k: usize| {
        let t = k as f64 * CURVE_STEP_S;
        t >= o0 - 1.0 && t <= o1 + 1.0
    };
    let outside: Vec<f64> = nov
        .iter()
        .enumerate()
        .filter(|(k, _)| !in_transition(*k) && *k >= half && *k + half < nov.len())
        .map(|(_, &v)| v)
        .collect();
    let peak = nov
        .iter()
        .enumerate()
        .filter(|(k, _)| in_transition(*k))
        .map(|(_, &v)| v)
        .fold(f64::NEG_INFINITY, f64::max);
    let novelty_ratio = if peak.is_finite() && !outside.is_empty() {
        let mut sorted = outside.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p95 = sorted[((sorted.len() - 1) as f64 * 0.95) as usize];
        // Novelty can be negative (a steady passage); compare from the
        // render's median so the ratio reads "how much bigger a change".
        let (med, mad) = median_mad(&outside);
        let base = (p95 - med).max(mad);
        ((peak - med) / base).max(0.0)
    } else {
        1.0
    };
    let jerk = timbre_jerk(&frames);
    let jerk_in: Vec<f64> = jerk
        .iter()
        .enumerate()
        .filter(|(k, _)| in_transition(*k))
        .map(|(_, &v)| v)
        .collect();
    let jerk_out: Vec<f64> = jerk
        .iter()
        .enumerate()
        .filter(|(k, _)| !in_transition(*k))
        .map(|(_, &v)| v)
        .collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let jerk_ratio = if jerk_out.is_empty() || mean(&jerk_out) <= 1e-12 {
        1.0
    } else {
        mean(&jerk_in) / mean(&jerk_out)
    };

    // Clipping inside the overlap, on the full-rate mix.
    let (a, b) = (
        ((o0 * input.rate as f64) as usize * ch).min(input.mix.len()),
        ((o1 * input.rate as f64) as usize * ch).min(input.mix.len()),
    );
    let clip_share = if b > a {
        input.mix[a..b].iter().filter(|s| s.abs() >= 0.999).count() as f64 / (b - a) as f64
    } else {
        0.0
    };

    let mut card = Scorecard {
        loud_dip_lu: dip.clamp(0.0, LOUD_CAP_LU),
        loud_bump_lu: bump.clamp(0.0, LOUD_CAP_LU),
        energy_hole_s: hole,
        low_clash_s: low_clash,
        beat_phase_ms,
        flam,
        roughness_x,
        vocal_clash_s,
        novelty_ratio,
        jerk_ratio,
        clip_share,
        cut_s: input.cut_s,
        stretch_cost: input.stretch_cost,
        composite: 0.0,
    };
    card.composite = card.hand_composite();
    card
}

/// Jerk magnitude of the (lightly smoothed) timbre trajectory per frame.
fn timbre_jerk(frames: &[Vec<f32>]) -> Vec<f64> {
    let n = frames.len();
    if n < 8 {
        return vec![0.0; n];
    }
    let dim = frames[0].len();
    // 5-frame moving average (0.5 s).
    let smooth: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(2);
            let hi = (i + 3).min(n);
            (0..dim)
                .map(|d| frames[lo..hi].iter().map(|f| f[d] as f64).sum::<f64>() / (hi - lo) as f64)
                .collect()
        })
        .collect();
    let mut out = vec![0.0; n];
    for i in 3..n {
        let j: f64 = (0..dim)
            .map(|d| {
                let v = smooth[i][d] - 3.0 * smooth[i - 1][d] + 3.0 * smooth[i - 2][d]
                    - smooth[i - 3][d];
                v * v
            })
            .sum::<f64>()
            .sqrt();
        out[i] = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const RATE: u32 = 22_050;

    fn tone(freqs: &[f64], secs: f64, amp: f64) -> Vec<f32> {
        (0..(RATE as f64 * secs) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                (freqs.iter().map(|f| (2.0 * PI * f * t).sin()).sum::<f64>() * amp
                    / freqs.len() as f64) as f32
            })
            .collect()
    }

    fn mixed(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(x, y)| x + y).collect()
    }

    fn ramp(len: usize, from: usize, to: usize, up: bool) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = ((i as f64 - from as f64) / (to - from) as f64).clamp(0.0, 1.0);
                (if up { t } else { 1.0 - t }) as f32
            })
            .collect()
    }

    fn input<'a>(
        out_deck: &'a [f32],
        in_deck: &'a [f32],
        mix: &'a [f32],
        overlap: (f64, f64),
        bodies: (f64, f64),
    ) -> ScoreInput<'a> {
        ScoreInput {
            rate: RATE,
            channels: 1,
            out_deck,
            in_deck,
            mix,
            overlap,
            out_body_db: bodies.0,
            in_body_db: bodies.1,
            vocals: None,
            cut_s: 0.0,
            stretch_cost: 0.0,
        }
    }

    #[test]
    fn dissonance_is_largest_near_a_quarter_critical_band() {
        // Two partials at 400 Hz: roughest ~15–30 Hz apart, smooth in unison
        // and at a fifth.
        let unison = dissonance(400.0, 1.0, 400.0, 1.0);
        let rough = dissonance(400.0, 1.0, 420.0, 1.0);
        let fifth = dissonance(400.0, 1.0, 600.0, 1.0);
        assert!(unison.abs() < 1e-9);
        assert!(rough > 5.0 * fifth, "{rough} {fifth}");
    }

    #[test]
    fn a_linear_crossfade_of_equal_tones_dips_and_a_constant_power_one_does_not() {
        let secs = 20.0;
        let n = (RATE as f64 * secs) as usize;
        let (o0, o1) = (8.0, 12.0);
        let (a0, a1) = ((o0 * RATE as f64) as usize, (o1 * RATE as f64) as usize);
        // Uncorrelated material (different tones) at the same level.
        let a = tone(&[220.0, 330.0, 440.0], secs, 0.5);
        let b = tone(&[247.0, 370.0, 494.0], secs, 0.5);
        let body = {
            let mut k = KWeighting::new(RATE as f64);
            let ms = a.iter().map(|&s| k.process(s as f64).powi(2)).sum::<f64>() / n as f64;
            lufs(2.0 * ms)
        };
        let down = ramp(n, a0, a1, false);
        let up = ramp(n, a0, a1, true);
        let out_lin: Vec<f32> = a.iter().zip(&down).map(|(x, g)| x * g).collect();
        let in_lin: Vec<f32> = b.iter().zip(&up).map(|(x, g)| x * g).collect();
        let mix_lin = mixed(&out_lin, &in_lin);
        let lin = score(&input(&out_lin, &in_lin, &mix_lin, (o0, o1), (body, body)));
        let out_pow: Vec<f32> = a
            .iter()
            .zip(&down)
            .map(|(x, g)| x * (*g * PI as f32 / 2.0).sin())
            .collect();
        let in_pow: Vec<f32> = b
            .iter()
            .zip(&up)
            .map(|(x, g)| x * (*g * PI as f32 / 2.0).sin())
            .collect();
        let mix_pow = mixed(&out_pow, &in_pow);
        let pow = score(&input(&out_pow, &in_pow, &mix_pow, (o0, o1), (body, body)));
        assert!(lin.loud_dip_lu > 1.5, "linear dip {}", lin.loud_dip_lu);
        assert!(
            pow.loud_dip_lu < lin.loud_dip_lu - 1.0,
            "{} vs {}",
            pow.loud_dip_lu,
            lin.loud_dip_lu
        );
    }

    #[test]
    fn a_gap_is_an_energy_hole() {
        let secs = 16.0;
        let n = (RATE as f64 * secs) as usize;
        let a = tone(&[220.0], secs, 0.5);
        let b = tone(&[330.0], secs, 0.5);
        let cut = (8.0 * RATE as f64) as usize;
        let resume = (10.0 * RATE as f64) as usize;
        let out: Vec<f32> = (0..n).map(|i| if i < cut { a[i] } else { 0.0 }).collect();
        let inc: Vec<f32> = (0..n)
            .map(|i| if i >= resume { b[i] } else { 0.0 })
            .collect();
        let mix = mixed(&out, &inc);
        let card = score(&input(&out, &inc, &mix, (8.0, 10.0), (-12.0, -12.0)));
        assert!(card.energy_hole_s > 1.2, "{}", card.energy_hole_s);
    }

    #[test]
    fn overlapping_basslines_count_and_a_bass_swap_does_not() {
        let secs = 16.0;
        let n = (RATE as f64 * secs) as usize;
        let (o0, o1) = (6.0, 10.0);
        let bass_a = tone(&[55.0, 82.0], secs, 0.6);
        let bass_b = tone(&[61.0, 92.0], secs, 0.6);
        let (a0, a1) = ((o0 * RATE as f64) as usize, (o1 * RATE as f64) as usize);
        let down = ramp(n, a0, a1, false);
        let up = ramp(n, a0, a1, true);
        let out: Vec<f32> = bass_a
            .iter()
            .zip(&down)
            .map(|(x, g)| x * g.sqrt())
            .collect();
        let inc: Vec<f32> = bass_b.iter().zip(&up).map(|(x, g)| x * g.sqrt()).collect();
        let mix = mixed(&out, &inc);
        let both = score(&input(&out, &inc, &mix, (o0, o1), (-10.0, -10.0)));
        // Swap at the middle within 0.25 s.
        let mid = (a0 + a1) / 2;
        let w = (0.125 * RATE as f64) as usize;
        let out_s: Vec<f32> = (0..n)
            .map(|i| {
                if i < mid - w {
                    bass_a[i]
                } else if i < mid + w {
                    bass_a[i] * ((mid + w - i) as f32 / (2 * w) as f32)
                } else {
                    0.0
                }
            })
            .collect();
        let in_s: Vec<f32> = (0..n)
            .map(|i| {
                if i > mid + w {
                    bass_b[i]
                } else if i > mid - w {
                    bass_b[i] * ((i - (mid - w)) as f32 / (2 * w) as f32)
                } else {
                    0.0
                }
            })
            .collect();
        let mix_s = mixed(&out_s, &in_s);
        let swap = score(&input(&out_s, &in_s, &mix_s, (o0, o1), (-10.0, -10.0)));
        assert!(both.low_clash_s > 1.5, "{}", both.low_clash_s);
        assert!(swap.low_clash_s < 0.5, "{}", swap.low_clash_s);
    }

    /// Clicks every `period` from `start`.
    fn clicks(secs: f64, start: f64, period: f64) -> Vec<f32> {
        let mut x = vec![0f32; (RATE as f64 * secs) as usize];
        let mut t = start;
        while t < secs {
            let i0 = (t * RATE as f64) as usize;
            for k in 0..200usize {
                if i0 + k < x.len() {
                    let env = (-(k as f32) / 30.0).exp();
                    x[i0 + k] += 0.8 * env * if k % 2 == 0 { 1.0 } else { -1.0 };
                }
            }
            t += period;
        }
        x
    }

    #[test]
    fn aligned_beats_pair_and_offset_beats_flam() {
        let secs = 16.0;
        let a = clicks(secs, 0.5, 0.5);
        let b_on = clicks(secs, 0.5, 0.5);
        let b_off = clicks(secs, 0.53, 0.5); // 30 ms late: a flam
        let both_on = mixed(&a, &b_on);
        let on = score(&input(&a, &b_on, &both_on, (4.0, 12.0), (-10.0, -10.0)));
        let both_off = mixed(&a, &b_off);
        let off = score(&input(&a, &b_off, &both_off, (4.0, 12.0), (-10.0, -10.0)));
        assert!(on.flam.unwrap() < 0.1, "{:?}", on.flam);
        assert!(on.beat_phase_ms.unwrap() < 6.0, "{:?}", on.beat_phase_ms);
        assert!(off.flam.unwrap() > 0.8, "{:?}", off.flam);
    }

    #[test]
    fn a_dissonant_overlap_is_rougher_than_a_consonant_one() {
        let secs = 12.0;
        let a = tone(&[261.6, 329.6, 392.0], secs, 0.5); // C major
        let cons = tone(&[261.6, 392.0, 523.2], secs, 0.5); // C, G, C
        let diss = tone(&[277.2, 349.2, 415.3], secs, 0.5); // C# major
        let m1 = mixed(&a, &cons);
        let c = score(&input(&a, &cons, &m1, (3.0, 9.0), (-10.0, -10.0)));
        let m2 = mixed(&a, &diss);
        let d = score(&input(&a, &diss, &m2, (3.0, 9.0), (-10.0, -10.0)));
        assert!(
            d.roughness_x > c.roughness_x + 0.01,
            "{} vs {}",
            d.roughness_x,
            c.roughness_x
        );
    }

    #[test]
    fn an_abrupt_timbre_change_stands_out_more_than_a_gradual_one() {
        let secs = 30.0;
        let n = (RATE as f64 * secs) as usize;
        let a = tone(&[220.0, 440.0, 660.0], secs, 0.4);
        let b: Vec<f32> = {
            // Noisy, bright material.
            let mut seed = 7u32;
            (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.3
                })
                .collect()
        };
        let cut = (15.0 * RATE as f64) as usize;
        let out_cut: Vec<f32> = (0..n).map(|i| if i < cut { a[i] } else { 0.0 }).collect();
        let in_cut: Vec<f32> = (0..n).map(|i| if i >= cut { b[i] } else { 0.0 }).collect();
        let mix_cut = mixed(&out_cut, &in_cut);
        let abrupt = score(&input(
            &out_cut,
            &in_cut,
            &mix_cut,
            (14.9, 15.1),
            (-12.0, -14.0),
        ));
        let (f0, f1) = ((9.0 * RATE as f64) as usize, (21.0 * RATE as f64) as usize);
        let down = ramp(n, f0, f1, false);
        let up = ramp(n, f0, f1, true);
        let out_f: Vec<f32> = a.iter().zip(&down).map(|(x, g)| x * g.sqrt()).collect();
        let in_f: Vec<f32> = b.iter().zip(&up).map(|(x, g)| x * g.sqrt()).collect();
        let mix_f = mixed(&out_f, &in_f);
        let gradual = score(&input(&out_f, &in_f, &mix_f, (9.0, 21.0), (-12.0, -14.0)));
        assert!(
            abrupt.jerk_ratio > gradual.jerk_ratio,
            "jerk {} vs {}",
            abrupt.jerk_ratio,
            gradual.jerk_ratio
        );
    }
}
