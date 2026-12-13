//! Track maps (AM2-D3): the whole-track analysis AutoMix2 plans from.
//!
//! `MapAnalyzer` takes the frames playback decodes (gapless, no ReplayGain,
//! no DSP), keeps a mono downmix at the analysis rate (~22–24 kHz, a few tens
//! of MB for a long track at most), and at `finish` runs Beat This! for beats
//! and downbeats, then one STFT pass that summarises every beat. Gaps the beat
//! tracker leaves (an ambient intro, a rubato passage, the tail of a fade) are
//! filled with unconfident units on the local pulse, so every audible second
//! has features. Times are seconds; levels are dB of the un-gained audio.

use serde::{Deserialize, Serialize};

use super::beats::{BeatModel, BeatTrack};
use super::signal::{
    db, decimation_factor, flux, log_mag, lufs, Decimator, KWeighting, SpectralMaps, Stft, BANDS,
    HOP, MFCC,
};
use crate::decode::PcmBuffer;

/// Bumped whenever a map's content or meaning changes (2, 2026-12-13: vocal
/// activity from the trained network; version-1 maps say vocals are unknown).
pub const MAP_VERSION: u32 = 2;
/// The momentary loudness curve's step and window.
pub const LOUDNESS_STEP_S: f64 = 0.1;
const MOMENTARY_S: f64 = 0.4;
/// Shortest track that gets a map.
pub const MIN_TRACK_S: f64 = 3.0;
/// Peak level below which audio is silence (−54 dBFS, as AutoMix).
const SILENCE_PEAK: f32 = 0.001_995;
/// Fewer tracked beats than this: the track has no usable pulse.
const MIN_BEATS: usize = 8;
/// A gap between tracked beats longer than this many local periods is filled.
const GAP_PERIODS: f64 = 1.75;
/// Unit length where the track has no pulse at all.
const PULSELESS_UNIT_S: f64 = 0.5;
/// Frames either side of a unit's start searched for its attack.
const ATTACK_FRAMES: usize = 2;

/// One beat (or a filled unit where no beat was tracked) and its summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeatUnit {
    /// Start, seconds.
    pub t: f64,
    /// Length (to the next unit), seconds.
    pub dur: f64,
    /// Tracked by the beat model; false for a filled unit.
    pub real: bool,
    pub downbeat: bool,
    /// Rhythm confidence: the beat probability times the local regularity
    /// of the pulse around it (0 when filled). Gates beat-matched recipes.
    pub conf: f32,
    /// Downbeat probability at the unit start (0 when filled).
    pub downbeat_conf: f32,
    /// K-weighted mono loudness over the unit, dB (BS.1770 offset applied).
    pub loud_db: f32,
    /// Energy per band (sub, low, low-mid, mid, high), dB.
    pub bands_db: [f32; BANDS],
    /// Mean spectral flux over the unit, and its peak at the unit start.
    pub onset: f32,
    pub attack: f32,
    pub chroma: [f32; 12],
    pub mfcc: [f32; MFCC],
    /// Probability that a voice sings in this unit: the mean of the vocal
    /// network's frames in it (0 when `TrackMap::vocals` is false).
    pub vocal: f32,
    /// Strongest partials of the unit's mean spectrum: `[Hz, magnitude]`.
    pub peaks: Vec<[f32; 2]>,
}

/// The analysis of one track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackMap {
    pub version: u32,
    /// Beat model used (`beat_this_small` / `beat_this`).
    pub model: String,
    pub duration_s: f64,
    pub source_rate: u32,
    pub channels: u16,
    /// First and last audible sample (−54 dBFS peak), seconds.
    pub first_audible_s: f64,
    pub last_audible_s: f64,
    /// Momentary loudness (400 ms windows) every `LOUDNESS_STEP_S` from 0, dB.
    pub loudness_db: Vec<f32>,
    /// Median tempo of the tracked beats, BPM (0 without a pulse).
    pub tempo_bpm: f64,
    /// Mean local regularity of the tracked beats: the share of the 16
    /// inter-beat intervals around each beat within ±5 % of their median.
    pub steadiness: f64,
    /// Share of the audible time covered by a regular pulse.
    pub beat_coverage: f64,
    /// Mean rhythm confidence (`BeatUnit::conf`) of the tracked beats.
    pub beat_confidence: f64,
    /// Vocal activity was estimated (`BeatUnit::vocal`); false when the
    /// vocal network could not run, and vocals are unknown.
    #[serde(default)]
    pub vocals: bool,
    pub units: Vec<BeatUnit>,
}

#[derive(Debug)]
pub enum MapError {
    TooShort,
    BadFormat,
    Cancelled,
    Beats(String),
    File(crate::Error),
}

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MapError::TooShort => f.write_str("track too short to map"),
            MapError::BadFormat => f.write_str("invalid sample format"),
            MapError::Cancelled => f.write_str("mapping cancelled"),
            MapError::Beats(e) => write!(f, "{e}"),
            MapError::File(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for MapError {}

impl TrackMap {
    /// Finite, in range, ordered: safe to plan from.
    pub fn is_valid(&self) -> bool {
        let finite = |v: f64| v.is_finite();
        self.version == MAP_VERSION
            && finite(self.duration_s)
            && self.duration_s >= MIN_TRACK_S
            && self.first_audible_s <= self.last_audible_s
            && self.last_audible_s <= self.duration_s + 0.01
            && finite(self.tempo_bpm)
            && (0.0..=1.0).contains(&self.steadiness)
            && (0.0..=1.0).contains(&self.beat_coverage)
            && (0.0..=1.0).contains(&self.beat_confidence)
            && !self.units.is_empty()
            && self.units.windows(2).all(|w| w[0].t < w[1].t)
            && self.units.iter().all(|u| {
                finite(u.t)
                    && finite(u.dur)
                    && u.dur > 0.0
                    && u.loud_db.is_finite()
                    && u.bands_db.iter().all(|v| v.is_finite())
                    && u.mfcc.iter().all(|v| v.is_finite())
                    && u.chroma.iter().all(|v| v.is_finite())
                    && (0.0..=1.0).contains(&u.vocal)
            })
            && self.loudness_db.iter().all(|v| v.is_finite())
    }

    /// The unit containing time `t` (clamped to the first / last).
    pub fn unit_at(&self, t: f64) -> usize {
        let i = self.units.partition_point(|u| u.t <= t);
        i.saturating_sub(1).min(self.units.len().saturating_sub(1))
    }

    /// Momentary loudness at `t`, dB.
    pub fn loudness_at(&self, t: f64) -> f32 {
        if self.loudness_db.is_empty() {
            return -120.0;
        }
        let i = ((t / LOUDNESS_STEP_S).round().max(0.0) as usize).min(self.loudness_db.len() - 1);
        self.loudness_db[i]
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("map serializes")
    }

    /// Parse a stored map; `None` unless it parses and `is_valid`.
    pub fn from_json(json: &str) -> Option<TrackMap> {
        let map: TrackMap = serde_json::from_str(json).ok()?;
        map.is_valid().then_some(map)
    }
}

/// Push interface: feed decoded blocks, then `finish` with a beat model.
pub struct MapAnalyzer {
    rate: u32,
    channels: usize,
    factor: u32,
    decim: Decimator,
    /// Mono downmix at the analysis rate.
    mono: Vec<f32>,
    block: Vec<f32>,
    frames: u64,
    first_loud: Option<u64>,
    last_loud: Option<u64>,
}

impl MapAnalyzer {
    pub fn new(rate: u32, channels: usize) -> Result<Self, MapError> {
        if rate == 0 || channels == 0 {
            return Err(MapError::BadFormat);
        }
        let factor = decimation_factor(rate);
        Ok(Self {
            rate,
            channels,
            factor,
            decim: Decimator::new(factor),
            mono: Vec::new(),
            block: Vec::new(),
            frames: 0,
            first_loud: None,
            last_loud: None,
        })
    }

    /// Interleaved, normalized `f32` frames.
    pub fn push(&mut self, samples: &[f32]) {
        let ch = self.channels;
        self.block.clear();
        for (i, frame) in samples.chunks_exact(ch).enumerate() {
            let mut sum = 0.0f32;
            let mut loud = false;
            for &s in frame {
                sum += s;
                loud |= s.abs() > SILENCE_PEAK;
            }
            if loud {
                let at = self.frames + i as u64;
                self.first_loud.get_or_insert(at);
                self.last_loud = Some(at);
            }
            self.block.push(sum / ch as f32);
        }
        self.frames += (samples.len() / ch) as u64;
        let block = std::mem::take(&mut self.block);
        self.decim.push(&block, &mut self.mono);
        self.block = block;
    }

    pub fn push_pcm(&mut self, buf: &PcmBuffer) {
        match buf {
            PcmBuffer::F32(v) => self.push(v),
            PcmBuffer::I32(v) => {
                let f: Vec<f32> = v.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                self.push(&f);
            }
        }
    }

    /// The analysis-rate mono, its rate, and the track's length in seconds,
    /// without the analysis (the lab's vocal features).
    pub fn into_mono(mut self) -> (Vec<f32>, u32, f64) {
        self.decim.finish(&mut self.mono);
        let duration_s = self.frames as f64 / self.rate as f64;
        (self.mono, self.rate / self.factor, duration_s)
    }

    /// Track beats and summarise the track.
    pub fn finish(mut self, model: &mut BeatModel) -> Result<TrackMap, MapError> {
        self.decim.finish(&mut self.mono);
        let duration_s = self.frames as f64 / self.rate as f64;
        if duration_s < MIN_TRACK_S {
            return Err(MapError::TooShort);
        }
        let arate = self.rate / self.factor;
        let tracked = model.track(&self.mono, arate).map_err(MapError::Beats)?;
        let vocal = model.vocal_probs(&self.mono, arate);
        let (first_audible_s, last_audible_s) = match (self.first_loud, self.last_loud) {
            (Some(a), Some(b)) => (
                a as f64 / self.rate as f64,
                (b + 1) as f64 / self.rate as f64,
            ),
            _ => (0.0, 0.0),
        };
        Ok(summarise(
            &self.mono,
            arate as f64,
            &tracked,
            Summary {
                model: model.size.label(),
                duration_s,
                source_rate: self.rate,
                channels: self.channels as u16,
                first_audible_s,
                last_audible_s,
                vocal: vocal.as_deref(),
            },
        ))
    }
}

/// What `finish` knows besides the analysis-rate signal and the beats.
pub(crate) struct Summary<'a> {
    pub model: &'a str,
    pub duration_s: f64,
    pub source_rate: u32,
    pub channels: u16,
    pub first_audible_s: f64,
    pub last_audible_s: f64,
    /// The vocal network's probability per frame (`vocal::FPS`), when it ran.
    pub vocal: Option<&'a [f32]>,
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    values[values.len() / 2]
}

/// Unit start times: the tracked beats, with gaps filled on the local pulse
/// and the audible region covered before the first and after the last beat.
/// Returns `(t, tracked index)` per unit.
fn unit_times(beats: &[f64], first: f64, last: f64, duration: f64) -> Vec<(f64, Option<usize>)> {
    let mut out = Vec::new();
    if beats.len() < MIN_BEATS {
        let mut t = first.max(0.0);
        while t < last.max(first + PULSELESS_UNIT_S) && t < duration {
            out.push((t, None));
            t += PULSELESS_UNIT_S;
        }
        return out;
    }
    let mut ibis: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    let period = median(&mut ibis).max(0.2);
    // Before the first beat, back to the first audible moment.
    let mut lead = Vec::new();
    let mut t = beats[0] - period;
    while t > first - period * 0.5 && t >= 0.0 {
        lead.push(t);
        t -= period;
    }
    out.extend(lead.into_iter().rev().map(|t| (t, None)));
    for (i, &b) in beats.iter().enumerate() {
        out.push((b, Some(i)));
        if let Some(&next) = beats.get(i + 1) {
            let gap = next - b;
            if gap > GAP_PERIODS * period {
                let n = (gap / period).round().max(2.0) as usize;
                let step = gap / n as f64;
                for k in 1..n {
                    out.push((b + step * k as f64, None));
                }
            }
        }
    }
    let mut t = beats[beats.len() - 1] + period;
    while t < last && t < duration {
        out.push((t, None));
        t += period;
    }
    out
}

/// Beats per side of the local fit and of the regularity window.
const SMOOTH_HALF: usize = 4;
const REGULAR_HALF: usize = 8;
/// An interval within this of the local median counts as regular.
const REGULAR_TOL: f64 = 0.05;

/// Remove the tracker's timing jitter: each beat inside a regular run (no
/// interval outside 0.7–1.4× the window's median) moves onto the local
/// least-squares line through the beats around it, if that is within 30 ms:
/// ±8 beats where the run is that long (the first and last beats of a run,
/// where mixes happen, are extrapolated and need the longer window), else ±4.
/// Gaps, tempo changes and isolated beats stay as tracked.
pub fn smooth_beats(beats: &[f64]) -> Vec<f64> {
    let mut out = beats.to_vec();
    for i in 0..beats.len() {
        if let Some(fit) = [2 * SMOOTH_HALF, SMOOTH_HALF]
            .into_iter()
            .find_map(|half| line_fit_at(beats, i, half))
        {
            if (fit - beats[i]).abs() < 0.03 {
                out[i] = fit;
            }
        }
    }
    out
}

/// The least-squares line through the `2 · half + 1` beats around `i`
/// (shifted inward at the ends), evaluated at `i`; `None` when there are not
/// enough beats or the window is not one regular run.
fn line_fit_at(beats: &[f64], i: usize, half: usize) -> Option<f64> {
    let n = beats.len();
    let width = 2 * half + 1;
    if n < width {
        return None;
    }
    let lo = i.saturating_sub(half).min(n - width);
    let hi = lo + width - 1;
    let ibis: Vec<f64> = (lo..hi).map(|j| beats[j + 1] - beats[j]).collect();
    let med = median(&mut ibis.clone());
    if ibis.iter().any(|&x| x > 1.4 * med || x < 0.7 * med) {
        return None;
    }
    let m = width as f64;
    let (mut sk, mut st, mut skk, mut skt) = (0.0, 0.0, 0.0, 0.0);
    for (j, &t) in beats.iter().enumerate().take(hi + 1).skip(lo) {
        let k = j as f64;
        sk += k;
        st += t;
        skk += k * k;
        skt += k * t;
    }
    let den = m * skk - sk * sk;
    if den.abs() < 1e-12 {
        return None;
    }
    let b = (m * skt - sk * st) / den;
    let a = (st - b * sk) / m;
    Some(a + b * i as f64)
}

/// Per beat: the share of the `2 · REGULAR_HALF` intervals around it within
/// `REGULAR_TOL` of their median.
fn regularity(beats: &[f64]) -> Vec<f32> {
    let n = beats.len();
    if n < 3 {
        return vec![0.0; n];
    }
    let ibis: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    (0..n)
        .map(|i| {
            let lo = i.saturating_sub(REGULAR_HALF);
            let hi = (i + REGULAR_HALF).min(ibis.len());
            let win = &ibis[lo..hi];
            if win.is_empty() {
                return 0.0;
            }
            let med = median(&mut win.to_vec());
            let ok = win
                .iter()
                .filter(|&&x| (x - med).abs() <= REGULAR_TOL * med)
                .count();
            ok as f32 / win.len() as f32
        })
        .collect()
}

/// Prefix sums of the K-weighted squared signal, for window means.
fn kweighted_prefix(mono: &[f32], rate: f64) -> Vec<f64> {
    let mut k = KWeighting::new(rate);
    let mut prefix = Vec::with_capacity(mono.len() + 1);
    let mut acc = 0.0f64;
    prefix.push(0.0);
    for &s in mono {
        let y = k.process(s as f64);
        acc += y * y;
        prefix.push(acc);
    }
    prefix
}

fn window_lufs(prefix: &[f64], rate: f64, from_s: f64, to_s: f64) -> f32 {
    let n = prefix.len() - 1;
    let a = ((from_s * rate).round().max(0.0) as usize).min(n);
    let b = ((to_s * rate).round().max(0.0) as usize).min(n);
    if b <= a {
        return -120.0;
    }
    // Mono downmix: count it as two channels, so a centred stereo mix reads
    // as BS.1770 would read the stereo.
    lufs(2.0 * (prefix[b] - prefix[a]) / (b - a) as f64) as f32
}

pub(crate) fn summarise(mono: &[f32], arate: f64, tracked: &BeatTrack, s: Summary<'_>) -> TrackMap {
    let prefix = kweighted_prefix(mono, arate);
    let steps = (s.duration_s / LOUDNESS_STEP_S).floor() as usize + 1;
    let loudness_db = (0..steps)
        .map(|k| {
            let c = k as f64 * LOUDNESS_STEP_S;
            let v = window_lufs(&prefix, arate, c - MOMENTARY_S / 2.0, c + MOMENTARY_S / 2.0);
            (v * 10.0).round() / 10.0
        })
        .collect();

    let beats = smooth_beats(&tracked.beats);
    let reg = regularity(&beats);
    let times = unit_times(&beats, s.first_audible_s, s.last_audible_s, s.duration_s);
    let maps = SpectralMaps::new(arate);
    let mut stft = Stft::new();
    let n_frames = Stft::frames(mono.len());
    let frame_t = |f: usize| (f * HOP) as f64 / arate;

    // Flux per frame first (cheap to keep: one float per frame).
    let mut power = Vec::new();
    let mut prev_log: Vec<f32> = Vec::new();
    let mut cur_log: Vec<f32> = Vec::new();
    let mut fluxes = Vec::with_capacity(n_frames);
    // Mean power spectrum per unit, filled during the same pass.
    let bins = super::signal::FFT_SIZE / 2 + 1;
    let mut acc = vec![0f64; bins];
    let mut acc_frames = 0usize;
    let mut unit_power: Vec<Vec<f32>> = Vec::with_capacity(times.len());
    let mut unit_flux: Vec<(f64, usize)> = vec![(0.0, 0); times.len()];
    let mut u = 0usize;
    let unit_end = |u: usize| -> f64 {
        times
            .get(u + 1)
            .map(|x| x.0)
            .unwrap_or_else(|| (times[u].0 + 0.5).min(s.duration_s))
    };
    for f in 0..n_frames {
        stft.power(mono, f, &mut power);
        log_mag(&power, &mut cur_log);
        let fl = if prev_log.is_empty() {
            0.0
        } else {
            flux(&prev_log, &cur_log)
        };
        std::mem::swap(&mut prev_log, &mut cur_log);
        fluxes.push(fl);
        if times.is_empty() {
            continue;
        }
        let t = frame_t(f);
        if t < times[0].0 {
            continue;
        }
        while u < times.len() && t >= unit_end(u) {
            unit_power.push(mean_power(&acc, acc_frames));
            acc.iter_mut().for_each(|a| *a = 0.0);
            acc_frames = 0;
            u += 1;
        }
        if u >= times.len() {
            continue;
        }
        for (a, &p) in acc.iter_mut().zip(&power) {
            *a += p as f64;
        }
        acc_frames += 1;
        unit_flux[u].0 += fl as f64;
        unit_flux[u].1 += 1;
    }
    while unit_power.len() < times.len() {
        unit_power.push(mean_power(&acc, acc_frames));
        acc.iter_mut().for_each(|a| *a = 0.0);
        acc_frames = 0;
    }

    let units: Vec<BeatUnit> = times
        .iter()
        .enumerate()
        .map(|(i, &(t, tracked_index))| {
            let end = unit_end(i);
            let p = &unit_power[i];
            let bands = maps.bands(p);
            let start_frame = (t * arate / HOP as f64).round() as usize;
            let lo = start_frame.saturating_sub(ATTACK_FRAMES).min(fluxes.len());
            let hi = (start_frame + ATTACK_FRAMES + 1).min(fluxes.len());
            let attack = fluxes[lo..hi.max(lo)]
                .iter()
                .copied()
                .fold(0.0f32, f32::max);
            let (fsum, fcount) = unit_flux[i];
            BeatUnit {
                t,
                dur: (end - t).max(1e-3),
                real: tracked_index.is_some(),
                downbeat: tracked_index.is_some_and(|j| tracked.downbeat[j]),
                conf: tracked_index.map_or(0.0, |j| tracked.beat_conf[j] * reg[j]),
                downbeat_conf: tracked_index.map_or(0.0, |j| tracked.downbeat_conf[j]),
                loud_db: window_lufs(&prefix, arate, t, end),
                bands_db: bands.map(|e| db(e as f64) as f32),
                onset: if fcount > 0 {
                    (fsum / fcount as f64) as f32
                } else {
                    0.0
                },
                attack,
                chroma: maps.chroma(p),
                mfcc: maps.mfcc(p),
                vocal: s.vocal.map_or(0.0, |v| {
                    super::vocal::mean_over(v, t, end - t).clamp(0.0, 1.0)
                }),
                peaks: maps.peaks(p).into_iter().map(|(hz, m)| [hz, m]).collect(),
            }
        })
        .collect();

    let ibis: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    let (tempo_bpm, steadiness, beat_coverage) = if beats.len() >= MIN_BEATS {
        let period = median(&mut ibis.clone()).max(1e-3);
        let steadiness = reg.iter().map(|&r| r as f64).sum::<f64>() / reg.len() as f64;
        let covered: f64 = ibis.iter().filter(|&&x| x <= 1.5 * period).sum();
        let audible = (s.last_audible_s - s.first_audible_s).max(1e-3);
        (
            60.0 / period,
            steadiness.clamp(0.0, 1.0),
            (covered / audible).clamp(0.0, 1.0),
        )
    } else {
        (0.0, 0.0, 0.0)
    };
    let real_conf: Vec<f64> = units
        .iter()
        .filter(|u| u.real)
        .map(|u| u.conf as f64)
        .collect();
    let beat_confidence = if real_conf.is_empty() {
        0.0
    } else {
        real_conf.iter().sum::<f64>() / real_conf.len() as f64
    };

    TrackMap {
        version: MAP_VERSION,
        model: s.model.to_string(),
        duration_s: s.duration_s,
        source_rate: s.source_rate,
        channels: s.channels,
        first_audible_s: s.first_audible_s,
        last_audible_s: s.last_audible_s,
        loudness_db,
        tempo_bpm,
        steadiness,
        beat_coverage,
        beat_confidence: beat_confidence.clamp(0.0, 1.0),
        vocals: s.vocal.is_some(),
        units,
    }
}

fn mean_power(acc: &[f64], frames: usize) -> Vec<f32> {
    let n = frames.max(1) as f64;
    acc.iter().map(|&a| (a / n) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click track: short noise bursts every `period`, accent every 4th.
    fn clicks(rate: f64, secs: f64, period: f64) -> Vec<f32> {
        let mut x = vec![0f32; (rate * secs) as usize];
        let mut seed = 1u32;
        let mut t = 0.5;
        let mut n = 0;
        while t < secs - 0.1 {
            let start = (t * rate) as usize;
            let amp = if n % 4 == 0 { 0.9 } else { 0.5 };
            for i in 0..(0.03 * rate) as usize {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let noise = ((seed >> 16) as f32 / 32768.0) - 1.0;
                let env = (-(i as f32) / (0.006 * rate as f32)).exp();
                if start + i < x.len() {
                    x[start + i] += amp * noise * env;
                }
            }
            t += period;
            n += 1;
        }
        x
    }

    fn fake_beats(start: f64, period: f64, n: usize) -> BeatTrack {
        let beats: Vec<f64> = (0..n).map(|i| start + i as f64 * period).collect();
        BeatTrack {
            downbeat: (0..n).map(|i| i % 4 == 0).collect(),
            beat_conf: vec![0.9; n],
            downbeat_conf: vec![0.8; n],
            beats,
        }
    }

    fn summary(duration_s: f64) -> Summary<'static> {
        Summary {
            model: "test",
            duration_s,
            source_rate: 22_050,
            channels: 1,
            first_audible_s: 0.0,
            last_audible_s: duration_s,
            vocal: None,
        }
    }

    #[test]
    fn units_follow_the_beats_and_fill_gaps_and_edges() {
        let mut beats: Vec<f64> = (0..20).map(|i| 2.0 + i as f64 * 0.5).collect();
        // A 3-beat hole after beat 9.
        beats.retain(|&b| !(6.6..7.9).contains(&b));
        let units = unit_times(&beats, 0.2, 15.0, 16.0);
        // Leading fill back on the 0.5 s pulse to the unit that holds the
        // first audible moment (0.2 s).
        assert!(units[0].0.abs() < 1e-9, "{:?}", &units[..3]);
        assert!(units[0].1.is_none());
        // The hole is filled on the pulse.
        let filled: Vec<f64> = units
            .iter()
            .filter(|u| u.1.is_none() && u.0 > 6.0 && u.0 < 8.0)
            .map(|u| u.0)
            .collect();
        assert_eq!(filled.len(), 2, "{filled:?}");
        // Trailing fill up to the last audible moment.
        assert!(units.last().unwrap().0 > 14.0);
        assert!(units.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn smoothing_removes_frame_jitter_but_keeps_gaps() {
        // True pulse 0.4823 s, reported on whole 20 ms frames: a sawtooth
        // error ramping 2.3 ms a beat and wrapping every ~8.7 beats (the
        // worst case: on real tracks the logit refinement removes most of it
        // first). Beats 10..14 are missing.
        let truth: Vec<f64> = (0..40).map(|i| 1.0 + i as f64 * 0.4823).collect();
        let mut quantised: Vec<f64> = truth.iter().map(|t| (t * 50.0).round() / 50.0).collect();
        quantised.drain(10..14);
        let truth_kept: Vec<f64> = truth
            .iter()
            .enumerate()
            .filter(|(i, _)| !(10..14).contains(i))
            .map(|(_, &t)| t)
            .collect();
        let smoothed = smooth_beats(&quantised);
        let err = |v: &[f64], keep: &dyn Fn(usize) -> bool| {
            v.iter()
                .zip(&truth_kept)
                .enumerate()
                .filter(|(i, _)| keep(*i))
                .map(|(_, (a, b))| (a - b).abs())
                .fold(0.0, f64::max)
        };
        let n = smoothed.len();
        // The long run after the gap (indices 10..36) gets the ±8 window: from
        // ±10 ms of sawtooth to within 6 ms, ends included (two percussive
        // onsets read as a flam only beyond ~10 ms).
        let after_gap = |i: usize| i >= 18;
        assert!(err(&quantised, &after_gap) > 0.008);
        assert!(
            err(&smoothed, &after_gap) < 0.006,
            "{}",
            err(&smoothed, &after_gap)
        );
        // Right next to the gap the beats stay as tracked.
        assert_eq!(smoothed[9], quantised[9]);
        assert_eq!(smoothed[10], quantised[10]);
        let reg = regularity(&smoothed);
        assert!(reg[n - 5] > 0.99, "{:?}", &reg[n - 8..]);
    }

    #[test]
    fn a_click_track_summarises_with_loud_attacks_on_the_beats() {
        let rate = 22_050.0;
        let x = clicks(rate, 12.0, 0.5);
        let tracked = fake_beats(0.5, 0.5, 23);
        let map = summarise(&x, rate, &tracked, summary(12.0));
        assert!(map.is_valid());
        assert!((map.tempo_bpm - 120.0).abs() < 0.5);
        assert!(map.steadiness > 0.99);
        let real: Vec<&BeatUnit> = map.units.iter().filter(|u| u.real).collect();
        assert_eq!(real.len(), 23);
        // Attacks at the beat starts are far above the flux between clicks.
        let mean_onset = real.iter().map(|u| u.onset).sum::<f32>() / real.len() as f32;
        assert!(real.iter().all(|u| u.attack > 2.0 * mean_onset));
        assert!(map.units.iter().filter(|u| u.downbeat).count() >= 5);
        // JSON round trip.
        let back = TrackMap::from_json(&map.to_json()).expect("parses");
        assert_eq!(back, map);
    }

    #[test]
    fn loudness_curve_tracks_a_fade() {
        let rate = 22_050.0;
        let secs = 8.0;
        let x: Vec<f32> = (0..(rate * secs) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let g = if t < 4.0 {
                    1.0
                } else {
                    10f64.powf(-(t - 4.0) * 6.0 / 20.0)
                };
                (0.3 * g * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as f32
            })
            .collect();
        let map = summarise(&x, rate, &fake_beats(0.5, 0.5, 4), summary(secs));
        let at = |t: f64| map.loudness_at(t);
        assert!((at(2.0) - at(3.0)).abs() < 0.3);
        // −6 dB per second during the fade.
        assert!(
            (at(5.0) - at(6.0) - 6.0).abs() < 0.6,
            "{} {}",
            at(5.0),
            at(6.0)
        );
    }
}
