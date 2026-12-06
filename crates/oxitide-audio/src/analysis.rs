//! Whole-track analysis and its stored form (V2 T42, V2-D14 / V2-D28).
//!
//! `analyze_track` makes one pass over a decoded track, block by block, and
//! produces a `TrackAnalysis`: both ends' AutoMix measures (what
//! `automix::plan_from_measures` plans from instead of measuring the
//! held-back tail and the pre-read head), a whole-track tempo, a coarse
//! energy curve and two spectral numbers. It never holds the whole track:
//! level blocks and peaks are taken from the full-rate samples as they pass,
//! and only the first and last `EDGE_WINDOW_S` of a reduced-rate mono
//! downmix (for the edge beat grids) plus the whole-track onset flux (for the
//! tempo, capped at `MAX_TEMPO_S`) are kept.
//!
//! Every level is in dB of the **un-gained** audio (before ReplayGain); the
//! planner adds each side's gain at plan time. Times are seconds (or ms where
//! named), never frames at one rate.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use serde::{Deserialize, Serialize};

use crate::automix::{
    self, BeatGrid, Clip, EndingKind, ANALYSIS_RATE, FFT_SIZE, HOP, SILENCE_THRESHOLD,
};
use crate::decode::{PcmBuffer, PcmFormat, PcmSink, StreamInfo};
use oxitide_core::TrackRef;

/// The stored form's version. T43 stores it beside the JSON and re-analyses
/// a track whose stored version differs; any field added, removed or
/// re-defined bumps it.
pub const ANALYSIS_VERSION: u32 = 1;

/// How much of each end the edge measures cover (level curve, mono audio for
/// the beat grid): more than the longest held-back tail (12 s crossfade +
/// 14 s hold) and the 20 s pre-read head.
pub const EDGE_WINDOW_S: f64 = 30.0;

/// Silence edges are stored for playback gains from `-EDGE_GAIN_SPAN_DB` to
/// `+EDGE_GAIN_SPAN_DB` in 1 dB steps: entry `k` is the edge at gain
/// `k - EDGE_GAIN_SPAN_DB` dB, i.e. where the un-gained audio crosses
/// AutoMix's −54 dBFS silence threshold moved down by that gain.
pub const EDGE_GAIN_SPAN_DB: usize = 30;
/// Entries in each silence-edge list.
pub const EDGE_STEPS: usize = 2 * EDGE_GAIN_SPAN_DB + 1;

/// The energy curve's block length.
pub const ENERGY_STEP_S: f64 = 2.0;
/// The whole-track tempo looks at most this much of a track (its start).
pub const MAX_TEMPO_S: f64 = 1200.0;
/// Shorter tracks are not analysed (AutoMix measures them live).
pub const MIN_TRACK_S: f64 = 3.0;
/// The summaries describe what a transition with the default hold sees: a
/// tail and a head this long (a 6 s crossfade plus the 14 s AutoMix hold;
/// the 20 s pre-read).
pub const SUMMARY_WINDOW_S: f64 = 20.0;
/// Brightness and low end are read up to this frequency, below the
/// downmix's Nyquist at every supported rate.
pub const SPECTRUM_TOP_HZ: f64 = 5000.0;
/// Low end: power below this frequency.
pub const LOW_END_HZ: f64 = 150.0;
/// `low_end_db` of a silent track.
pub const LOW_END_FLOOR_DB: f64 = -60.0;

/// A 50 ms level curve over one end of a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LevelCurve {
    /// Where block 0 starts, in seconds: before the track's end for an end
    /// curve, after its start (always 0) for a start curve.
    pub from_s: f64,
    /// Block length in seconds (`floor(rate × 0.05)` frames, as AutoMix's
    /// live levels).
    pub block_s: f64,
    /// Each block's mean power over all channels, in tenths of a dB of the
    /// un-gained audio (−1200 = the −120 dB floor). Serialized as base64 of
    /// little-endian `i16`s.
    #[serde(with = "base64_i16")]
    pub db10: Vec<i16>,
}

/// A fitted beat grid: beat `i` is at `first_s + i × period_s`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredGrid {
    pub bpm: f64,
    pub period_s: f64,
    /// The first beat, in seconds from the start of the analysed window.
    pub first_s: f64,
    /// Onset strength per beat (unitless, the conditioned envelope; picks the
    /// phase when the planner halves a grid).
    pub strength: Vec<f32>,
    /// 0..1, as `automix::BeatGrid::confidence`.
    pub confidence: f64,
}

/// The end of a track as the planner sees it at 0 dB through a
/// `SUMMARY_WINDOW_S` tail: for mixes, readouts and SQL queries. The planner
/// itself re-derives these from the curve over its own tail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndSummary {
    pub ending: EndingKind,
    /// Seconds of silence after the audible end.
    pub trailing_silence_s: f64,
    /// Seconds from the fade start to the audible end.
    pub decline_s: f64,
    /// Seconds before the track's end where the fade (or decay) starts.
    pub fade_start_s: f64,
    /// Body level, dB of the un-gained audio (gain-relative).
    pub body_db: f64,
}

/// The start of a track as the planner sees it at 0 dB through a
/// `SUMMARY_WINDOW_S` head.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartSummary {
    /// Seconds of leading silence (capped at `automix::MAX_LEAD_TRIM_S`).
    pub lead_silence_s: f64,
    pub cold_open: bool,
    /// Seconds from the first audible sound to the body.
    pub intro_s: f64,
    /// Body level, dB of the un-gained audio (gain-relative).
    pub body_db: f64,
}

/// What AutoMix needs about a track's end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndMeasures {
    /// `None` when the end is too short or silent to measure.
    pub summary: Option<EndSummary>,
    /// Trailing silence in ms at each playback gain (`EDGE_STEPS` entries,
    /// see `EDGE_GAIN_SPAN_DB`): from the end of the last frame whose peak
    /// is over the threshold to the track's end. `None`: nothing is audible
    /// at that gain.
    pub silence_ms: Vec<Option<u32>>,
    /// The last `EDGE_WINDOW_S` (gain-relative).
    pub levels: LevelCurve,
    /// The grid of the last `EDGE_WINDOW_S`; `None` when it has no onsets.
    pub grid: Option<StoredGrid>,
    /// Where that grid's window starts, seconds before the track's end.
    pub grid_from_s: f64,
}

/// What AutoMix needs about a track's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartMeasures {
    pub summary: Option<StartSummary>,
    /// Leading silence in ms at each playback gain (as `EndMeasures`): the
    /// first frame whose peak is over the threshold. `None`: nothing audible.
    pub silence_ms: Vec<Option<u32>>,
    /// The first `EDGE_WINDOW_S` (gain-relative).
    pub levels: LevelCurve,
    /// The grid of the first `EDGE_WINDOW_S` (window from the track start).
    pub grid: Option<StoredGrid>,
}

/// Both ends of a track, as the engine's `MeasureSource` hands them over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredMeasures {
    /// The decoded length, seconds; the engine uses a stored end only when
    /// the tail it holds ends there.
    pub duration_s: f64,
    pub end: EndMeasures,
    pub start: StartMeasures,
}

/// A whole-track tempo estimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub bpm: f64,
    /// 0..1, as `automix::BeatGrid::confidence`.
    pub confidence: f64,
}

/// Everything `analyze_track` learns about a track; serialized as the
/// `analysis.features` JSON, stored with `ANALYSIS_VERSION`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackAnalysis {
    /// Decoded length, seconds.
    pub duration_s: f64,
    pub end: EndMeasures,
    pub start: StartMeasures,
    /// `None` when the track has no onsets (or too few) to fit a grid.
    pub tempo: Option<Tempo>,
    /// RMS per `ENERGY_STEP_S` block from the start (the last block may be
    /// shorter), dBFS of the un-gained audio, 0.1 dB (gain-relative).
    pub energy_db: Vec<f32>,
    /// Power-weighted spectral centroid of the downmix between 20 Hz and
    /// `SPECTRUM_TOP_HZ`, Hz (0 for a silent track). Gain-independent; it
    /// compares tracks with each other (the box downmix rolls off ~3 dB by
    /// 5 kHz), it is not an absolute measure.
    pub brightness_hz: f64,
    /// Power below `LOW_END_HZ` relative to the power between 20 Hz and
    /// `SPECTRUM_TOP_HZ`, dB (≤ 0, floored at `LOW_END_FLOOR_DB`; the floor
    /// for a silent track). Gain-independent.
    pub low_end_db: f64,
}

impl TrackAnalysis {
    /// The edges, for the engine's `MeasureSource`.
    pub fn measures(&self) -> StoredMeasures {
        StoredMeasures {
            duration_s: self.duration_s,
            end: self.end.clone(),
            start: self.start.clone(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("analysis serializes")
    }

    /// Parse a stored analysis; `None` when it does not parse or fails
    /// `StoredMeasures::is_valid`.
    pub fn from_json(json: &str) -> Option<TrackAnalysis> {
        let analysis: TrackAnalysis = serde_json::from_str(json).ok()?;
        analysis.measures().is_valid().then_some(analysis)
    }
}

fn finite_in(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}

impl LevelCurve {
    fn is_valid(&self) -> bool {
        finite_in(self.from_s, 0.0, 1e6)
            && finite_in(self.block_s, 0.01, 0.2)
            && !self.db10.is_empty()
            && self.db10.len() <= 4000
            && self.db10.iter().all(|&d| (-1200..=60).contains(&d))
    }
}

impl StoredGrid {
    fn is_valid(&self) -> bool {
        finite_in(self.period_s, 0.1, 3.0)
            && finite_in(self.bpm, 20.0, 600.0)
            && finite_in(self.first_s, -10.0, 1e6)
            && finite_in(self.confidence, 0.0, 1.0)
            && !self.strength.is_empty()
            && self.strength.len() <= 4000
            && self.strength.iter().all(|s| s.is_finite())
    }
}

fn edges_valid(edges: &[Option<u32>]) -> bool {
    edges.len() == EDGE_STEPS
}

impl StoredMeasures {
    /// Whether the measures can be planned from: finite, in range, the
    /// expected sizes. The engine plans that side live otherwise.
    pub fn is_valid(&self) -> bool {
        let grid_ok = |g: &Option<StoredGrid>| g.as_ref().is_none_or(StoredGrid::is_valid);
        finite_in(self.duration_s, 0.0, 1e6)
            && self.duration_s > 0.0
            && edges_valid(&self.end.silence_ms)
            && edges_valid(&self.start.silence_ms)
            && self.end.levels.is_valid()
            && self.start.levels.is_valid()
            && grid_ok(&self.end.grid)
            && grid_ok(&self.start.grid)
            && finite_in(self.end.grid_from_s, 0.0, 1e6)
    }
}

/// Stored measures for tracks, asked by the engine at each AutoMix
/// transition (V2 T42): `measures` for the outgoing track (its end is used)
/// and for the incoming one (its start). Set by the app with
/// `Engine::set_measure_source`; without one every transition is measured
/// live. Answer `None` for anything not analysed (TIDAL tracks always).
///
/// It runs **on the playback worker** while the device plays out its ring
/// (~200 ms), so it must answer from memory or a quick indexed read and
/// never wait on a scan, a writer lock or the network. A panic is caught
/// and logged, and that side is measured live; so is an answer that fails
/// `StoredMeasures::is_valid`.
pub trait MeasureSource: Send + Sync {
    fn measures(&self, track: &TrackRef) -> Option<Arc<StoredMeasures>>;
}

/// Why `analyze_track` produced nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisError {
    /// Stopped between blocks.
    Cancelled,
    /// Under `MIN_TRACK_S` of audio.
    TooShort,
    /// A zero rate or channel count.
    BadFormat,
}

impl std::fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AnalysisError::Cancelled => "analysis cancelled",
            AnalysisError::TooShort => "track too short to analyse",
            AnalysisError::BadFormat => "invalid sample format",
        })
    }
}

impl std::error::Error for AnalysisError {}

/// Analyse a whole decoded track from its sample blocks: interleaved,
/// normalized `f32` (−1..1) at `rate` with `channels`, exactly the frames
/// playback decodes (from the start, gapless trimming on, no ReplayGain, no
/// DSP), so end-anchored positions line up with the engine's tail. Blocks
/// may be any length. `cancel` is checked before each block. Holds at most
/// a few MB whatever the track's length (see the module docs).
pub fn analyze_track<B: AsRef<[f32]>>(
    rate: u32,
    channels: usize,
    blocks: impl IntoIterator<Item = B>,
    cancel: &AtomicBool,
) -> Result<TrackAnalysis, AnalysisError> {
    let mut analyzer = TrackAnalyzer::new(rate, channels)?;
    for block in blocks {
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        analyzer.push(block.as_ref());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(AnalysisError::Cancelled);
    }
    analyzer.finish()
}

/// Why `analyze_file` produced nothing.
#[derive(Debug)]
pub enum FileAnalysisError {
    Analysis(AnalysisError),
    /// The file could not be opened or decoded (`Error::File`, as playback
    /// reports it).
    File(crate::Error),
}

impl std::fmt::Display for FileAnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileAnalysisError::Analysis(e) => e.fmt(f),
            FileAnalysisError::File(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for FileAnalysisError {}

/// Analyse a local file, decoded exactly as playback decodes it (the same
/// open, probe and gapless decoder as `StreamSource::File` playback, from
/// frame 0), so the stored ends line up with the engine's tail and head.
/// Blocking: the caller runs it on its own thread. `cancel` is checked
/// before every decoded buffer.
pub fn analyze_file(path: &Path, cancel: &AtomicBool) -> Result<TrackAnalysis, FileAnalysisError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(FileAnalysisError::Analysis(AnalysisError::Cancelled));
    }
    let track = crate::local::open(path, None, |_| {}).map_err(FileAnalysisError::File)?;
    let mut sink = AnalysisSink {
        analyzer: None,
        cancel,
        failed: None,
    };
    let decoded = track.decode(&mut sink);
    if let Some(e) = sink.failed {
        return Err(FileAnalysisError::Analysis(e));
    }
    decoded.map_err(FileAnalysisError::File)?;
    let analyzer = sink.analyzer.ok_or_else(|| {
        FileAnalysisError::File(crate::Error::File(format!("{}: no audio", path.display())))
    })?;
    analyzer.finish().map_err(FileAnalysisError::Analysis)
}

/// Frames whose peaks are gathered before the silence edges look at them
/// (`TrackAnalyzer::edge_chunk`).
const EDGE_CHUNK: usize = 64;

/// Feeds decoded buffers to a `TrackAnalyzer`; stops the decode (with an
/// error the caller replaces) on a cancel or a bad format.
struct AnalysisSink<'a> {
    analyzer: Option<TrackAnalyzer>,
    cancel: &'a AtomicBool,
    failed: Option<AnalysisError>,
}

impl AnalysisSink<'_> {
    fn stop(&mut self, why: AnalysisError) -> crate::Result<()> {
        self.failed = Some(why);
        Err(crate::Error::Decode(why.to_string()))
    }
}

impl PcmSink for AnalysisSink<'_> {
    fn preferred_format(&self) -> PcmFormat {
        PcmFormat::F32
    }

    fn on_stream_info(&mut self, info: &StreamInfo) -> crate::Result<()> {
        match TrackAnalyzer::new(info.sample_rate, info.channels as usize) {
            Ok(analyzer) => {
                self.analyzer = Some(analyzer);
                Ok(())
            }
            Err(e) => self.stop(e),
        }
    }

    fn on_samples(&mut self, buf: PcmBuffer) -> crate::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return self.stop(AnalysisError::Cancelled);
        }
        if let Some(analyzer) = self.analyzer.as_mut() {
            analyzer.push_pcm(&buf);
        }
        Ok(())
    }
}

/// `analyze_track` as a push interface, for a caller that drives the
/// decoder itself (dropping it cancels).
pub struct TrackAnalyzer {
    rate: u32,
    channels: usize,
    /// Position in the current frame (samples) and its peak / power so far.
    ch_pos: usize,
    frame_peak: f64,
    frame_power: f64,
    frames: u64,
    // 50 ms level blocks, full rate, all channels.
    block: usize,
    block_power: f64,
    block_fill: usize,
    blocks: u64,
    edge_blocks: usize,
    start_levels: Vec<f64>,
    end_levels: VecDeque<f64>,
    // RMS per `ENERGY_STEP_S`.
    energy_block: usize,
    energy_power: f64,
    energy_fill: usize,
    energy: Vec<f32>,
    // Silence edges: thresholds per gain step (descending), and the first and
    // the last frame audible at each step (its peak above the threshold).
    thresholds: Vec<f64>,
    first_above: Vec<Option<u64>>,
    last_above: Vec<Option<u64>>,
    /// Steps `first_found..` have their first frame: as the loudest peak so
    /// far grows it crosses the thresholds from the last (lowest) one up.
    first_found: usize,
    loudest: f64,
    /// The peaks of the frames not yet looked at for the edges (`edge_chunk`).
    peaks: [f64; EDGE_CHUNK],
    peaks_len: usize,
    peaks_max: f64,
    // The reduced-rate mono downmix (as `automix`'s onset envelope).
    factor: usize,
    mono_rate: f64,
    mono_sum: f64,
    mono_fill: usize,
    mono_count: u64,
    edge_mono: usize,
    start_mono: Vec<f32>,
    end_mono: VecDeque<f32>,
    // Streaming spectrum of the downmix: whole-track onset flux and power.
    fft: Arc<dyn Fft<f64>>,
    window: Vec<f64>,
    ring: Vec<f64>,
    ring_pos: usize,
    buffer: Vec<Complex<f64>>,
    previous: Vec<f64>,
    low_bins: usize,
    stft_frames: u64,
    max_flux: usize,
    low_flux: Vec<f32>,
    full_flux: Vec<f32>,
    spectrum: Vec<f64>,
}

impl TrackAnalyzer {
    pub fn new(rate: u32, channels: usize) -> Result<TrackAnalyzer, AnalysisError> {
        if rate == 0 || channels == 0 {
            return Err(AnalysisError::BadFormat);
        }
        let block = automix::level_block(rate);
        let edge_blocks = (EDGE_WINDOW_S * rate as f64 / block as f64).ceil() as usize;
        let factor = ((rate as f64 / ANALYSIS_RATE).floor() as usize).max(1);
        let mono_rate = rate as f64 / factor as f64;
        let thresholds = (0..EDGE_STEPS)
            .map(|k| {
                let gain_db = k as f64 - EDGE_GAIN_SPAN_DB as f64;
                SILENCE_THRESHOLD / 10f64.powf(gain_db / 20.0)
            })
            .collect();
        let bins = FFT_SIZE / 2;
        Ok(TrackAnalyzer {
            rate,
            channels,
            ch_pos: 0,
            frame_peak: 0.0,
            frame_power: 0.0,
            frames: 0,
            block,
            block_power: 0.0,
            block_fill: 0,
            blocks: 0,
            edge_blocks,
            start_levels: Vec::with_capacity(edge_blocks),
            end_levels: VecDeque::with_capacity(edge_blocks + 1),
            energy_block: ((rate as f64 * ENERGY_STEP_S) as usize).max(1),
            energy_power: 0.0,
            energy_fill: 0,
            energy: Vec::new(),
            thresholds,
            first_above: vec![None; EDGE_STEPS],
            last_above: vec![None; EDGE_STEPS],
            first_found: EDGE_STEPS,
            loudest: 0.0,
            peaks: [0.0; EDGE_CHUNK],
            peaks_len: 0,
            peaks_max: 0.0,
            factor,
            mono_rate,
            mono_sum: 0.0,
            mono_fill: 0,
            mono_count: 0,
            edge_mono: (EDGE_WINDOW_S * mono_rate).ceil() as usize,
            start_mono: Vec::new(),
            end_mono: VecDeque::new(),
            fft: FftPlanner::<f64>::new().plan_fft_forward(FFT_SIZE),
            window: (0..FFT_SIZE)
                .map(|i| {
                    0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / FFT_SIZE as f64).cos()
                })
                .collect(),
            ring: vec![0.0; FFT_SIZE],
            ring_pos: 0,
            buffer: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            previous: vec![0.0; bins],
            low_bins: ((200.0 * FFT_SIZE as f64 / mono_rate).ceil() as usize).clamp(2, bins),
            stft_frames: 0,
            max_flux: (MAX_TEMPO_S * mono_rate / HOP as f64) as usize,
            low_flux: Vec::new(),
            full_flux: Vec::new(),
            spectrum: vec![0.0; bins],
        })
    }

    /// Feed interleaved samples (a frame may straddle two calls).
    ///
    /// Whole frames take a fast path; a frame split across calls goes sample by sample.
    /// Both do the same arithmetic in the same order, so the result does not depend on
    /// how the samples were cut into calls.
    pub fn push(&mut self, samples: &[f32]) {
        let mut rest = samples;
        while self.ch_pos != 0 {
            let Some((&s, tail)) = rest.split_first() else {
                return;
            };
            self.push_sample(s);
            rest = tail;
        }
        let factor_samples = self.channels * self.factor;
        let mut frames = rest.chunks_exact(self.channels);
        for frame in &mut frames {
            // A frame starts with nothing gathered (`ch_pos` is 0), and the downmix
            // closes on a frame boundary (`factor_samples` is a whole number of frames).
            let (mut peak, mut power) = (0.0f64, 0.0f64);
            for &s in frame {
                let s = s as f64;
                peak = peak.max(s.abs());
                power += s * s;
                self.mono_sum += s;
            }
            self.mono_fill += self.channels;
            if self.mono_fill == factor_samples {
                let mono = self.mono_sum / factor_samples as f64;
                self.mono_sum = 0.0;
                self.mono_fill = 0;
                self.push_mono(mono);
            }
            self.end_frame(peak, power);
        }
        for &s in frames.remainder() {
            self.push_sample(s);
        }
    }

    /// One sample of a frame split across `push` calls.
    fn push_sample(&mut self, s: f32) {
        let factor_samples = self.channels * self.factor;
        let s = s as f64;
        self.frame_peak = self.frame_peak.max(s.abs());
        self.frame_power += s * s;
        self.mono_sum += s;
        self.mono_fill += 1;
        if self.mono_fill == factor_samples {
            let mono = self.mono_sum / factor_samples as f64;
            self.mono_sum = 0.0;
            self.mono_fill = 0;
            self.push_mono(mono);
        }
        self.ch_pos += 1;
        if self.ch_pos == self.channels {
            self.ch_pos = 0;
            let peak = std::mem::take(&mut self.frame_peak);
            let power = std::mem::take(&mut self.frame_power);
            self.end_frame(peak, power);
        }
    }

    /// `push` for a decoder buffer (`I32` is normalized as playback does).
    pub fn push_pcm(&mut self, buf: &PcmBuffer) {
        match buf {
            PcmBuffer::F32(v) => self.push(v),
            PcmBuffer::I32(v) => {
                let samples: Vec<f32> = v.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                self.push(&samples);
            }
        }
    }

    fn end_frame(&mut self, peak: f64, power: f64) {
        self.peaks[self.peaks_len] = peak;
        self.peaks_len += 1;
        self.peaks_max = self.peaks_max.max(peak);
        self.block_power += power;
        self.block_fill += 1;
        if self.block_fill == self.block {
            self.close_block();
        }
        self.energy_power += power;
        self.energy_fill += 1;
        if self.energy_fill == self.energy_block {
            self.close_energy();
        }
        self.frames += 1;
        if self.peaks_len == EDGE_CHUNK {
            self.edge_chunk();
        }
    }

    /// Looks at the gathered peaks for the silence edges: a frame is audible at a gain
    /// step when its peak is above that step's threshold. Done per chunk rather than per
    /// frame (most of a hi-res track's analysis time went to a per-frame step lookup):
    ///
    /// - first frames: only a chunk holding a new loudest peak can cross a threshold
    ///   for the first time, so the others are skipped (after a track's opening, nearly
    ///   all of them);
    /// - last frames: walking the chunk back from its end, a step's last audible frame
    ///   here is where the running loudest first goes above its threshold; the walk
    ///   stops once every step has one, usually within a few frames.
    ///
    /// The comparisons are the per-frame ones, so the edges are the same frames.
    fn edge_chunk(&mut self) {
        let start = self.frames - self.peaks_len as u64;
        let peaks = &self.peaks[..self.peaks_len];
        if self.peaks_max > self.loudest {
            for (i, &peak) in peaks.iter().enumerate() {
                if peak > self.loudest {
                    self.loudest = peak;
                    while self.first_found > 0 && self.thresholds[self.first_found - 1] < peak {
                        self.first_found -= 1;
                        self.first_above[self.first_found] = Some(start + i as u64);
                    }
                }
            }
        }
        let mut found = EDGE_STEPS;
        let mut running = 0.0;
        for (i, &peak) in peaks.iter().enumerate().rev() {
            if peak > running {
                running = peak;
                while found > 0 && self.thresholds[found - 1] < peak {
                    found -= 1;
                    self.last_above[found] = Some(start + i as u64);
                }
                if found == 0 {
                    break;
                }
            }
        }
        self.peaks_len = 0;
        self.peaks_max = 0.0;
    }

    fn close_block(&mut self) {
        let mean = self.block_power / (self.block_fill * self.channels) as f64;
        self.block_power = 0.0;
        self.block_fill = 0;
        if self.start_levels.len() < self.edge_blocks {
            self.start_levels.push(mean);
        }
        if self.end_levels.len() == self.edge_blocks {
            self.end_levels.pop_front();
        }
        self.end_levels.push_back(mean);
        self.blocks += 1;
    }

    fn close_energy(&mut self) {
        let mean = self.energy_power / (self.energy_fill * self.channels) as f64;
        self.energy_power = 0.0;
        self.energy_fill = 0;
        self.energy.push(round_to(power_db(mean), 1) as f32);
    }

    fn push_mono(&mut self, sample: f64) {
        if self.start_mono.len() < self.edge_mono {
            self.start_mono.push(sample as f32);
        }
        if self.end_mono.len() == self.edge_mono {
            self.end_mono.pop_front();
        }
        self.end_mono.push_back(sample as f32);
        self.mono_count += 1;
        self.ring[self.ring_pos] = sample;
        self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
        let count = self.mono_count as usize;
        if count >= FFT_SIZE && (count - FFT_SIZE).is_multiple_of(HOP) {
            self.spectrum_frame();
        }
    }

    /// One frame of the onset envelope's STFT (the same window, hop and
    /// band split as `automix`'s), over the last `FFT_SIZE` mono samples.
    fn spectrum_frame(&mut self) {
        // The ring's oldest sample is at `ring_pos`: copy it out in its two runs, in order.
        let (newer, older) = self.ring.split_at(self.ring_pos);
        for ((slot, &sample), &w) in self
            .buffer
            .iter_mut()
            .zip(older.iter().chain(newer))
            .zip(&self.window)
        {
            *slot = Complex::new(sample * w, 0.0);
        }
        self.fft.process(&mut self.buffer);
        let first = self.stft_frames == 0;
        let (mut low_sum, mut full_sum) = (0.0, 0.0);
        let bins = FFT_SIZE / 2;
        for k in 0..bins {
            let bin = self.buffer[k];
            self.spectrum[k] += bin.norm_sqr();
            let magnitude = (1.0 + 1000.0 * bin.norm()).ln();
            let rise = if first {
                0.0
            } else {
                (magnitude - self.previous[k]).max(0.0)
            };
            self.previous[k] = magnitude;
            full_sum += rise;
            if k < self.low_bins {
                low_sum += rise;
            }
        }
        if self.low_flux.len() < self.max_flux {
            self.low_flux.push(low_sum as f32);
            self.full_flux.push(full_sum as f32);
        }
        self.stft_frames += 1;
    }

    /// Bytes held in buffers: bounded by the edge windows and the tempo cap,
    /// never by the track's length beyond those.
    #[cfg(test)]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.start_levels.capacity() * 8
            + self.end_levels.capacity() * 8
            + self.energy.capacity() * 4
            + self.start_mono.capacity() * 4
            + self.end_mono.capacity() * 4
            + (self.low_flux.capacity() + self.full_flux.capacity()) * 4
            + (self.ring.capacity() + self.window.capacity() + self.spectrum.capacity()) * 8
    }

    pub fn finish(mut self) -> Result<TrackAnalysis, AnalysisError> {
        let rate = self.rate;
        let r = rate as f64;
        if (self.frames as f64) < MIN_TRACK_S * r {
            return Err(AnalysisError::TooShort);
        }
        if self.block_fill > 0 {
            self.close_block();
        }
        if self.energy_fill > 0 {
            self.close_energy();
        }
        if self.peaks_len > 0 {
            self.edge_chunk();
        }
        let total = self.frames;
        let duration_s = total as f64 / r;
        let ms = |frames: u64| (frames as f64 * 1000.0 / r).round() as u32;
        let lead_ms = self.first_above.iter().map(|first| first.map(ms)).collect();
        let trail_ms = self
            .last_above
            .iter()
            .map(|last| last.map(|f| ms(total - f - 1)))
            .collect();
        let block_s = round_to(self.block as f64 / r, 7);
        let end_from_block = self.blocks - self.end_levels.len() as u64;
        let end_levels = LevelCurve {
            from_s: round_to(
                (total as f64 - (end_from_block * self.block as u64) as f64) / r,
                5,
            ),
            block_s,
            db10: self.end_levels.iter().map(|&p| db10(p)).collect(),
        };
        let start_levels = LevelCurve {
            from_s: 0.0,
            block_s,
            db10: self.start_levels.iter().map(|&p| db10(p)).collect(),
        };
        let mono_rate = self.mono_rate.round() as u32;
        let grid_of = |samples: &[f64]| {
            automix::analyze_beats(&Clip {
                samples,
                channels: 1,
                rate: mono_rate,
            })
            .map(|g| stored_grid(&g))
        };
        let end_mono: Vec<f64> = self.end_mono.iter().map(|&s| s as f64).collect();
        let end_grid = grid_of(&end_mono);
        drop(end_mono);
        let start_mono: Vec<f64> = self.start_mono.iter().map(|&s| s as f64).collect();
        let start_grid = grid_of(&start_mono);
        drop(start_mono);
        let mono_from = self.mono_count - self.end_mono.len() as u64;
        let grid_from_s = round_to(
            (total as f64 - (mono_from * self.factor as u64) as f64) / r,
            5,
        );
        let mut end = EndMeasures {
            summary: None,
            silence_ms: trail_ms,
            levels: end_levels,
            grid: end_grid,
            grid_from_s,
        };
        let mut start = StartMeasures {
            summary: None,
            silence_ms: lead_ms,
            levels: start_levels,
            grid: start_grid,
        };
        end.summary = automix::end_summary(&end, duration_s, rate).map(round_end_summary);
        start.summary = automix::start_summary(&start, duration_s, rate).map(round_start_summary);
        let tempo = self.tempo();
        let (brightness_hz, low_end_db) = self.balance();
        Ok(TrackAnalysis {
            duration_s: round_to(duration_s, 4),
            end,
            start,
            tempo,
            energy_db: self.energy,
            brightness_hz,
            low_end_db,
        })
    }

    fn tempo(&self) -> Option<Tempo> {
        let low: Vec<f64> = self.low_flux.iter().map(|&v| v as f64).collect();
        let full: Vec<f64> = self.full_flux.iter().map(|&v| v as f64).collect();
        let env = automix::envelope_from_flux(&low, &full, self.mono_rate / HOP as f64)?;
        drop((low, full));
        let grid: BeatGrid = automix::grid_from_envelope(&env)?;
        Some(Tempo {
            bpm: round_to(grid.bpm, 2),
            confidence: round_to(grid.confidence, 3),
        })
    }

    /// (`brightness_hz`, `low_end_db`) from the downmix's summed spectrum.
    fn balance(&self) -> (f64, f64) {
        let hz = |k: usize| k as f64 * self.mono_rate / FFT_SIZE as f64;
        let (mut total, mut weighted, mut low) = (0.0, 0.0, 0.0);
        for (k, &p) in self.spectrum.iter().enumerate() {
            let f = hz(k);
            if !(20.0..=SPECTRUM_TOP_HZ).contains(&f) {
                continue;
            }
            total += p;
            weighted += f * p;
            if f < LOW_END_HZ {
                low += p;
            }
        }
        if total <= 1e-12 {
            return (0.0, LOW_END_FLOOR_DB);
        }
        let low_db = (10.0 * (low / total).max(1e-12).log10()).max(LOW_END_FLOOR_DB);
        (round_to(weighted / total, 0), round_to(low_db, 1))
    }
}

fn round_to(value: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    (value * scale).round() / scale
}

fn power_db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

fn db10(power: f64) -> i16 {
    (power_db(power) * 10.0).round().clamp(-1200.0, 60.0) as i16
}

fn stored_grid(g: &BeatGrid) -> StoredGrid {
    StoredGrid {
        bpm: round_to(g.bpm, 2),
        period_s: round_to(g.period_s, 6),
        first_s: round_to(g.beats_s[0], 4),
        strength: g.strength.iter().map(|&s| round_to(s, 2) as f32).collect(),
        confidence: round_to(g.confidence, 3),
    }
}

fn round_end_summary(s: EndSummary) -> EndSummary {
    EndSummary {
        trailing_silence_s: round_to(s.trailing_silence_s, 3),
        decline_s: round_to(s.decline_s, 3),
        fade_start_s: round_to(s.fade_start_s, 3),
        body_db: round_to(s.body_db, 1),
        ..s
    }
}

fn round_start_summary(s: StartSummary) -> StartSummary {
    StartSummary {
        lead_silence_s: round_to(s.lead_silence_s, 3),
        intro_s: round_to(s.intro_s, 3),
        body_db: round_to(s.body_db, 1),
        ..s
    }
}

mod base64_i16 {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(values: &[i16], s: S) -> Result<S::Ok, S::Error> {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<i16>, D::Error> {
        let text = String::deserialize(d)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(serde::de::Error::custom)?;
        if bytes.len() % 2 != 0 {
            return Err(serde::de::Error::custom("odd byte count"));
        }
        Ok(bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::automix::tests::{drums, slow_intro, tone, RATE};
    use crate::automix::{
        features, plan_from_measures, plan_transition, Gained, TransitionKind, TransitionPlan,
    };
    use crate::dsp::{CrossfadeSettings, TransitionStyle};

    /// The held-back tail for a 6 s crossfade (plus the 14 s AutoMix hold)
    /// and the pre-read head.
    const TAIL_S: f64 = 20.0;
    const HEAD_S: f64 = 20.0;

    /// Stored ≈ live, for level-driven positions: half a level block of
    /// alignment either way, plus rounding.
    pub(crate) const POSITION_TOLERANCE_S: f64 = 0.06;
    /// Stored ≈ live, for levels.
    pub(crate) const LEVEL_TOLERANCE_DB: f64 = 0.3;

    /// As a decoder hands it over: `f32`.
    pub(crate) fn decoded(audio: &[f64]) -> Vec<f32> {
        audio.iter().map(|&s| s as f32).collect()
    }

    /// Analyse stereo `RATE` audio in decoder-sized blocks, and hand back
    /// what the engine would get: the stored JSON, parsed again.
    pub(crate) fn analyse(audio: &[f32]) -> TrackAnalysis {
        let blocks = audio.chunks(2 * 4096);
        let analysis = analyze_track(RATE, 2, blocks, &AtomicBool::new(false)).expect("analysis");
        TrackAnalysis::from_json(&analysis.to_json()).expect("round trip")
    }

    /// The last `seconds` of a track (the tail), at `gain_db`.
    pub(crate) fn tail_of(audio: &[f32], seconds: f64, gain_db: f64) -> Vec<f64> {
        let samples = (2.0 * seconds * RATE as f64) as usize;
        gained(&audio[audio.len().saturating_sub(samples)..], gain_db)
    }

    /// The first `seconds` of a track (the pre-read head), at `gain_db`.
    pub(crate) fn head_of(audio: &[f32], seconds: f64, gain_db: f64) -> Vec<f64> {
        let samples = ((2.0 * seconds * RATE as f64) as usize).min(audio.len());
        gained(&audio[..samples], gain_db)
    }

    /// As the engine applies ReplayGain to what it plans on.
    fn gained(audio: &[f32], gain_db: f64) -> Vec<f64> {
        let g = 10f64.powf(gain_db / 20.0);
        audio
            .iter()
            .map(|&s| (s as f64 * g).clamp(-1.0, 1.0))
            .collect()
    }

    fn clip(samples: &[f64]) -> Clip<'_> {
        Clip {
            samples,
            channels: 2,
            rate: RATE,
        }
    }

    fn secs(frames: usize) -> f64 {
        frames as f64 / RATE as f64
    }

    /// 24 s of body, a `fade_s` fade of `drop_db`, then 1 s of silence.
    fn fade_out(fade_s: f64, drop_db: f64) -> Vec<f32> {
        let mut audio = tone(24.0 + fade_s, |t| {
            if t < 24.0 {
                0.0
            } else {
                -drop_db * (t - 24.0) / fade_s
            }
        });
        audio.extend(vec![0.0; 2 * RATE as usize]);
        decoded(&audio)
    }

    fn hard_stop() -> Vec<f32> {
        let mut audio = tone(30.0, |_| 0.0);
        audio.extend(vec![0.0; 2 * RATE as usize]);
        decoded(&audio)
    }

    fn sparse_end() -> Vec<f32> {
        let mut audio = tone(30.0, |t| if t < 25.0 { 0.0 } else { -10.0 });
        audio.extend(vec![0.0; 2 * RATE as usize]);
        decoded(&audio)
    }

    fn cold_open() -> Vec<f32> {
        decoded(&tone(30.0, |_| 0.0))
    }

    fn slow_open() -> Vec<f32> {
        decoded(&slow_intro(4.0, 30.0))
    }

    /// A steady beat that fades out over its last 6 s (40 dB), then 1 s of
    /// silence: the stored 30 s grid window takes in the fade and the
    /// silence, the live one ends at the fade.
    fn faded_beats() -> Vec<f32> {
        let mut audio = drums(120.0, 40.0, 0.12, 1);
        let fade_from = audio.len() / 2 - 6 * RATE as usize;
        for (i, s) in audio.iter_mut().enumerate() {
            let at = (i / 2).saturating_sub(fade_from) as f64 / RATE as f64;
            *s *= 10f64.powf(-40.0 * at / 6.0 / 20.0);
        }
        audio.extend(vec![0.0; 2 * RATE as usize]);
        decoded(&audio)
    }

    /// 1.5 s of silence, then a steady beat: the stored start grid is
    /// re-timed from the trimmed lead.
    fn late_beats() -> Vec<f32> {
        let mut audio = vec![0.0; 3 * RATE as usize];
        audio.extend(drums(120.5, 38.5, 0.40, 2));
        decoded(&audio)
    }

    /// The left channel only (wide stereo: a mono downmix halves it).
    fn one_sided(audio: Vec<f32>) -> Vec<f32> {
        audio.chunks(2).flat_map(|frame| [frame[0], 0.0]).collect()
    }

    /// The right channel inverted (a mono downmix cancels it).
    fn inverted(audio: Vec<f32>) -> Vec<f32> {
        audio
            .chunks(2)
            .flat_map(|frame| [frame[0], -frame[1]])
            .collect()
    }

    /// The fixture pairs: (name, outgoing track, incoming track, beats).
    pub(crate) fn pairs() -> Vec<(&'static str, Vec<f32>, Vec<f32>, bool)> {
        vec![
            (
                "faded beats into a late start",
                faded_beats(),
                late_beats(),
                true,
            ),
            (
                "one-sided fade into inverted cold",
                one_sided(fade_out(6.0, 40.0)),
                inverted(cold_open()),
                false,
            ),
            (
                "inverted hard stop into one-sided slow",
                inverted(hard_stop()),
                one_sided(slow_open()),
                false,
            ),
            (
                "short fade into cold",
                fade_out(6.0, 40.0),
                cold_open(),
                false,
            ),
            (
                "long fade into cold",
                fade_out(10.0, 40.0),
                cold_open(),
                false,
            ),
            ("hard stop into slow", hard_stop(), slow_open(), false),
            ("hard stop into cold", hard_stop(), cold_open(), false),
            ("continuous", cold_open(), cold_open(), false),
            ("sparse into cold", sparse_end(), cold_open(), false),
            ("fade into slow", fade_out(6.0, 40.0), slow_open(), false),
            // 120 into 120.5: clear of beat matching's thresholds (16 beats
            // span 8 s, over the 7.5 s cap of a 6 s crossfade, so 8; they
            // drift 8 ms of the 30 ms allowed). The next test has a pair
            // right at a threshold.
            (
                "beat-steady",
                decoded(&drums(120.0, 40.0, 0.12, 1)),
                decoded(&drums(120.5, 40.0, 0.40, 2)),
                true,
            ),
        ]
    }

    /// Where a stored grid's beat lands against the live track's: the
    /// incoming beat nearest the overlap centre, in outgoing track time, off
    /// the outgoing grid (true beats at `a_offset + i × 60/a_bpm`).
    fn misalignment(plan: &TransitionPlan, tail_from_s: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
        let (skip, preroll) = (secs(plan.incoming_skip_frames), secs(plan.preroll_frames));
        let centre = preroll + secs(plan.mix_frames) / 2.0;
        let (pa, pb) = (60.0 / a.0, 60.0 / b.0);
        let head_time = centre - preroll + skip;
        let i = ((head_time - b.1) / pb).round();
        let incoming = b.1 + i * pb - skip + preroll + tail_from_s;
        let phase = ((incoming - a.1) / pa).rem_euclid(1.0);
        phase.min(1.0 - phase) * pa
    }

    /// 128 into 127 BPM sits at two thresholds for 16 beats: they drift
    /// 29.5 ms of the 30 ms allowed and span 7.5 s, a 6 s crossfade's cap.
    /// Live and stored periods differ in the fourth decimal, so one may pick
    /// 16 beats and the other 8. Both still beat-match, aligned.
    #[test]
    fn a_pair_at_the_drift_cap_beat_matches_either_way() {
        let a = decoded(&drums(128.0, 40.0, 0.12, 1));
        let b = decoded(&drums(127.0, 40.0, 0.40, 2));
        let (sa, sb) = (analyse(&a), analyse(&b));
        let blend = CrossfadeSettings {
            duration_ms: 6000,
            style: TransitionStyle::Blend,
            beat_match: true,
            ..Default::default()
        };
        let tail_from_s = sa.duration_s - TAIL_S;
        for plan in plans(&a, &b, &sa, &sb, &blend, (0.0, 0.0)) {
            assert_eq!(
                plan.report.kind,
                TransitionKind::BeatMatched,
                "{:?}",
                plan.report
            );
            assert!(
                matches!(plan.report.beats, Some(8 | 16)),
                "{:?}",
                plan.report
            );
            let error = misalignment(&plan, tail_from_s, (128.0, 0.12), (127.0, 0.40));
            assert!(
                error < 0.02,
                "misaligned by {error:.4} s: {:?}",
                plan.report
            );
        }
    }

    pub(crate) fn settings_for(beats: bool) -> Vec<CrossfadeSettings> {
        let mut all = Vec::new();
        for style in [
            TransitionStyle::Classic,
            TransitionStyle::Quick,
            TransitionStyle::Blend,
            TransitionStyle::Auto,
        ] {
            for beat_match in [false, true] {
                if beat_match && (!beats || style == TransitionStyle::Quick) {
                    continue;
                }
                all.push(CrossfadeSettings {
                    duration_ms: 6000,
                    trim_silence: true,
                    beat_match,
                    style,
                    ..Default::default()
                });
            }
        }
        all
    }

    /// Same style, same reason, same kind, and positions within tolerance.
    pub(crate) fn assert_agrees(live: &TransitionPlan, stored: &TransitionPlan, what: &str) {
        let (l, s) = (&live.report, &stored.report);
        assert_eq!(l.style, s.style, "{what}: style\nlive {l:?}\nstored {s:?}");
        assert_eq!(l.auto_reason, s.auto_reason, "{what}: reason");
        assert_eq!(l.kind, s.kind, "{what}: kind\nlive {l:?}\nstored {s:?}");
        assert_eq!(l.beats, s.beats, "{what}: beats");
        assert_eq!(
            std::mem::discriminant(&live.shape),
            std::mem::discriminant(&stored.shape),
            "{what}: shape"
        );
        // A beat-matched window may land a beat apart; level-driven ones
        // within half a block.
        let tolerance = match l.kind {
            TransitionKind::BeatMatched => 60.0 / 120.0 + POSITION_TOLERANCE_S,
            _ => POSITION_TOLERANCE_S,
        };
        for (name, a, b) in [
            ("preroll", live.preroll_frames, stored.preroll_frames),
            ("overlap", live.mix_frames, stored.mix_frames),
            (
                "skip",
                live.incoming_skip_frames,
                stored.incoming_skip_frames,
            ),
        ] {
            let diff = (secs(a) - secs(b)).abs();
            assert!(
                diff <= tolerance,
                "{what}: {name} live {:.3} s, stored {:.3} s",
                secs(a),
                secs(b)
            );
        }
        assert!(
            (live.ride_db - stored.ride_db).abs() <= RIDE_TOLERANCE_DB,
            "{what}: ride {} vs {}",
            live.ride_db,
            stored.ride_db
        );
    }

    /// Stored ≈ live, for Blend's ride. On percussive material a 50 ms
    /// block's power depends on where the block starts by ~0.5 dB, and the
    /// ride switches on at −0.5 dB, so a small ride can be on one way and off
    /// the other (an inaudible difference).
    pub(crate) const RIDE_TOLERANCE_DB: f64 = 1.0;

    /// The four ways a transition can be planned, given both tracks' audio.
    fn plans(
        a: &[f32],
        b: &[f32],
        sa: &TrackAnalysis,
        sb: &TrackAnalysis,
        settings: &CrossfadeSettings,
        gains: (f64, f64),
    ) -> [TransitionPlan; 4] {
        let tail = tail_of(a, TAIL_S, gains.0);
        let head = head_of(b, HEAD_S, gains.1);
        let (tail, head) = (clip(&tail), clip(&head));
        let end = Some(Gained {
            measures: &sa.end,
            gain_db: gains.0,
        });
        let start = Some(Gained {
            measures: &sb.start,
            gain_db: gains.1,
        });
        [
            plan_transition(&tail, Some(&head), settings),
            plan_from_measures(end, None, &tail, Some(&head), settings),
            plan_from_measures(None, start, &tail, Some(&head), settings),
            plan_from_measures(end, start, &tail, Some(&head), settings),
        ]
    }

    /// The planned transition is the same whether each side was stored or
    /// live, on every fixture, style and toggle (through the stored JSON).
    #[test]
    fn stored_and_live_sides_plan_the_same_transition() {
        for (name, a, b, beats) in pairs() {
            let (sa, sb) = (analyse(&a), analyse(&b));
            for s in settings_for(beats) {
                let [live, end, start, both] = plans(&a, &b, &sa, &sb, &s, (0.0, 0.0));
                assert!(!live.report.stored_end && !live.report.stored_start);
                assert!(end.report.stored_end && !end.report.stored_start);
                assert!(!start.report.stored_end && start.report.stored_start);
                assert!(both.report.stored_end && both.report.stored_start);
                for (side, plan) in [("end", &end), ("start", &start), ("both", &both)] {
                    assert_agrees(&live, plan, &format!("{name}, stored {side}, {s:?}"));
                }
            }
        }
    }

    /// What Auto measures agrees, field by field.
    #[test]
    fn stored_measures_agree_with_live_ones() {
        let auto = CrossfadeSettings {
            duration_ms: 6000,
            style: TransitionStyle::Auto,
            ..Default::default()
        };
        for (name, a, b, _) in pairs() {
            let (sa, sb) = (analyse(&a), analyse(&b));
            let tail = tail_of(&a, TAIL_S, 0.0);
            let head = head_of(&b, HEAD_S, 0.0);
            let live = features(&clip(&tail), Some(&clip(&head))).expect(name);
            let [_, _, _, both] = plans(&a, &b, &sa, &sb, &auto, (0.0, 0.0));
            let stored = both.report.features.expect(name);
            assert_eq!(live.ending, stored.ending, "{name}");
            assert_eq!(live.cold_open, stored.cold_open, "{name}");
            for (field, l, s) in [
                ("decline", live.decline_s, stored.decline_s),
                (
                    "trailing",
                    live.trailing_silence_s,
                    stored.trailing_silence_s,
                ),
                ("lead", live.lead_silence_s, stored.lead_silence_s),
                ("intro", live.intro_s, stored.intro_s),
            ] {
                assert!(
                    (l - s).abs() <= POSITION_TOLERANCE_S,
                    "{name}: {field} {l} vs {s}"
                );
            }
            for (field, l, s) in [
                ("out body", live.out_body_db, stored.out_body_db),
                ("in body", live.in_body_db, stored.in_body_db),
            ] {
                assert!(
                    (l - s).abs() <= LEVEL_TOLERANCE_DB,
                    "{name}: {field} {l} vs {s}"
                );
            }
        }
    }

    /// The beat grids at both ends agree with the live ones on a steady beat.
    #[test]
    fn stored_grids_agree_with_live_ones() {
        let a = decoded(&drums(128.0, 40.0, 0.12, 1));
        let sa = analyse(&a);
        let tail = tail_of(&a, TAIL_S, 0.0);
        let live = automix::analyze_beats(&clip(&tail)).unwrap();
        let stored = sa.end.grid.as_ref().unwrap();
        assert!(
            (live.bpm / stored.bpm - 1.0).abs() < 0.005,
            "{live:?} {stored:?}"
        );
        assert!(stored.confidence >= automix::CONFIDENCE_FLOOR);
        // Beats of the stored end grid sit on the true grid (first beat at
        // 0.12 s, every 60/128 s), in track time.
        let period = 60.0 / 128.0;
        let window = sa.duration_s - sa.end.grid_from_s;
        for i in 0..stored.strength.len() {
            let t = window + stored.first_s + i as f64 * stored.period_s;
            let phase = ((t - 0.12) / period).rem_euclid(1.0);
            assert!(phase.min(1.0 - phase) * period < 0.025, "beat {t:.3}");
        }
        let start = sa.start.grid.as_ref().unwrap();
        assert!((start.bpm / 128.0 - 1.0).abs() < 0.01, "{start:?}");
        let tempo = sa.tempo.as_ref().unwrap();
        assert!((tempo.bpm / 128.0 - 1.0).abs() < 0.01, "{tempo:?}");
        assert!(tempo.confidence >= automix::CONFIDENCE_FLOOR, "{tempo:?}");
    }

    /// Measures are taken before ReplayGain: the stored measures of the
    /// un-gained track, planned at a side's gain, give the live plan of the
    /// gained audio. The fade crosses the −54 dBFS silence threshold, so the
    /// gain moves the audible end (gains stay under full scale: the engine's
    /// clamp is not modelled).
    #[test]
    fn measures_are_independent_of_replay_gain() {
        let a = fade_out(6.0, 60.0);
        let b = slow_open();
        let (sa, sb) = (analyse(&a), analyse(&b));
        let peak = a.iter().fold(0.0f32, |m, s| m.max(s.abs())) as f64;
        let mut trimmed = Vec::new();
        for gains in [(-8.0f64, 3.0f64), (3.0, -8.0), (-3.5, 0.0)] {
            assert!(peak * 10f64.powf(gains.0.max(gains.1) / 20.0) < 1.0);
            for s in settings_for(false) {
                let [live, end, start, both] = plans(&a, &b, &sa, &sb, &s, gains);
                for (side, plan) in [("end", &end), ("start", &start), ("both", &both)] {
                    let what = format!("gains {gains:?}, stored {side}, {s:?}");
                    assert_agrees(&live, plan, &what);
                    let diff = live
                        .report
                        .trimmed_out_ms
                        .abs_diff(plan.report.trimmed_out_ms);
                    assert!(
                        diff as f64 <= POSITION_TOLERANCE_S * 1000.0,
                        "{what}: {diff} ms"
                    );
                }
                trimmed.push(both.report.trimmed_out_ms);
            }
        }
        // −8 dB hears the fade end ~0.8 s before +3 dB does (60 dB over 6 s).
        let (low, high) = (trimmed[0], trimmed[settings_for(false).len()]);
        assert!(
            low > high + 700,
            "trimmed {low} ms at -8 dB, {high} ms at +3 dB"
        );
    }

    /// Beat matching at non-zero gains: the grids are taken from the
    /// un-gained audio and not corrected (the onset envelope's log
    /// compression makes them only nearly gain-independent), and the plans
    /// still agree.
    #[test]
    fn beat_matched_plans_agree_at_other_gains() {
        let (a, b) = (faded_beats(), late_beats());
        let (sa, sb) = (analyse(&a), analyse(&b));
        let mut matched = 0;
        for gains in [(0.0, 0.0), (-6.0, -3.0), (2.0, -9.0)] {
            for s in settings_for(true).into_iter().filter(|s| s.beat_match) {
                let [live, end, start, both] = plans(&a, &b, &sa, &sb, &s, gains);
                for (side, plan) in [("end", &end), ("start", &start), ("both", &both)] {
                    assert_agrees(
                        &live,
                        plan,
                        &format!("gains {gains:?}, stored {side}, {s:?}"),
                    );
                }
                matched += usize::from(both.report.kind == TransitionKind::BeatMatched);
            }
        }
        // The re-windowed grids (a fade in the end window, a trimmed lead
        // before the start grid) really are what beat-matches.
        assert!(matched >= 3, "beat-matched {matched} times");
    }

    /// `analyze_file` decodes through playback's own path: the stored
    /// length is the decoded one, and it cancels and fails like playback.
    #[test]
    fn a_file_is_analysed_as_playback_decodes_it() {
        let path = crate::local::tests::long_wav();
        let never = AtomicBool::new(false);
        let analysis = analyze_file(&path, &never).expect("analysis");
        let mut sink = crate::decode::CollectSink::new();
        crate::local::open(&path, None, |_| {})
            .unwrap()
            .decode(&mut sink)
            .unwrap();
        let frames = sink.samples.len() as f64;
        assert!(
            (analysis.duration_s - frames / 8000.0).abs() < 1e-3,
            "{}",
            analysis.duration_s
        );
        assert!((analysis.duration_s - 12.5).abs() < 1e-3);
        assert!(analysis.end.summary.is_some() && analysis.start.summary.is_some());
        let cancelled = AtomicBool::new(true);
        assert!(matches!(
            analyze_file(&path, &cancelled),
            Err(FileAnalysisError::Analysis(AnalysisError::Cancelled))
        ));
        let missing = path.with_file_name("not-there.wav");
        assert!(matches!(
            analyze_file(&missing, &never),
            Err(FileAnalysisError::File(crate::Error::File(_)))
        ));
    }

    /// A cancel that lands mid-decode stops the decode at the next buffer.
    #[test]
    fn a_file_analysis_stops_mid_decode() {
        let cancel = AtomicBool::new(false);
        let mut sink = AnalysisSink {
            analyzer: None,
            cancel: &cancel,
            failed: None,
        };
        sink.on_stream_info(&StreamInfo {
            sample_rate: 8000,
            channels: 1,
            bits_per_sample: 16,
            format: PcmFormat::F32,
        })
        .unwrap();
        assert!(sink.on_samples(PcmBuffer::F32(vec![0.1; 800])).is_ok());
        cancel.store(true, Ordering::Relaxed);
        assert!(sink.on_samples(PcmBuffer::F32(vec![0.1; 800])).is_err());
        assert_eq!(sink.failed, Some(AnalysisError::Cancelled));
    }

    /// The incoming gain is applied to the stored level: Blend's ride.
    #[test]
    fn the_ride_follows_the_incoming_gain() {
        let a = decoded(&tone(30.0, |_| -12.0));
        let b = cold_open();
        let (sa, sb) = (analyse(&a), analyse(&b));
        let blend = CrossfadeSettings {
            duration_ms: 4000,
            style: TransitionStyle::Blend,
            ..Default::default()
        };
        for gain in [0.0, -4.0] {
            let [live, _, start, _] = plans(&a, &b, &sa, &sb, &blend, (0.0, gain));
            assert!(
                (live.ride_db - start.ride_db).abs() < LEVEL_TOLERANCE_DB,
                "{gain}"
            );
            assert!(
                (live.ride_db - (-6.0f64).max(-12.0 - gain)).abs() < 1.0,
                "{live:?}"
            );
        }
    }

    #[test]
    fn analysis_fields_and_units() {
        let fade = analyse(&fade_out(6.0, 40.0));
        assert!((fade.duration_s - 31.0).abs() < 1e-3, "{}", fade.duration_s);
        let end = fade.end.summary.as_ref().unwrap();
        assert_eq!(end.ending, EndingKind::FadeOut);
        assert!((end.trailing_silence_s - 1.0).abs() < 0.01, "{end:?}");
        assert!((4.0..6.0).contains(&end.decline_s), "{end:?}");
        assert!(
            (end.fade_start_s - end.decline_s - 1.0).abs() < 0.01,
            "{end:?}"
        );
        // The body is 0.3 × (0.7 sin + 0.3 sin): ~ −15.4 dBFS.
        assert!((end.body_db + 15.4).abs() < 0.5, "{end:?}");
        assert_eq!(fade.end.silence_ms.len(), EDGE_STEPS);
        assert_eq!(fade.end.silence_ms[EDGE_GAIN_SPAN_DB], Some(1000));
        // 16 blocks of 2 s (the last one 1 s), the body level, then silence.
        assert_eq!(fade.energy_db.len(), 16);
        assert!(
            (fade.energy_db[3] as f64 + 15.4).abs() < 0.5,
            "{:?}",
            fade.energy_db
        );
        assert_eq!(*fade.energy_db.last().unwrap(), -120.0);
        assert_eq!(fade.end.levels.db10.len(), 600);
        assert!((fade.end.levels.from_s - 30.0).abs() < 1e-3);

        let hard = analyse(&hard_stop()).end.summary.unwrap();
        assert_eq!(hard.ending, EndingKind::HardStop);
        let slow = analyse(&slow_open()).start.summary.unwrap();
        // Smoothed over ±200 ms, the body is reached a little before 4 s
        // (live reads the same; see the agreement test).
        assert!(
            !slow.cold_open && (slow.intro_s - 4.0).abs() < 0.25,
            "{slow:?}"
        );
        assert_eq!(slow.lead_silence_s, 0.0);
        let cold = analyse(&cold_open());
        assert!(cold.start.summary.as_ref().unwrap().cold_open);
        assert!(cold
            .tempo
            .is_none_or(|t| t.confidence < automix::CONFIDENCE_FLOOR));

        // Brightness and low end are ratios: a kick-heavy loop has more low
        // end than the tone, and the tone's 3 kHz partial makes it brighter
        // than a pure 220 Hz one.
        let kick = analyse(&decoded(&drums(120.0, 20.0, 0.1, 3)));
        assert!(
            kick.low_end_db > cold.low_end_db + 10.0,
            "{} {}",
            kick.low_end_db,
            cold.low_end_db
        );
        let pure: Vec<f64> = (0..RATE as usize * 10)
            .flat_map(|n| {
                let s = 0.3 * (2.0 * std::f64::consts::PI * 220.0 * n as f64 / RATE as f64).sin();
                [s, s]
            })
            .collect();
        let pure = analyse(&decoded(&pure));
        assert!(
            (pure.brightness_hz - 220.0).abs() < 30.0,
            "{}",
            pure.brightness_hz
        );
        // 0.7 at 220 Hz + 0.3 at 3 kHz (power 0.49 : 0.09, the box downmix
        // −3 dB there): ~570 Hz.
        assert!(
            (450.0..700.0).contains(&cold.brightness_hz),
            "{}",
            cold.brightness_hz
        );
        assert!(
            kick.brightness_hz < pure.brightness_hz,
            "{}",
            kick.brightness_hz
        );
        // A silent track has defined values.
        let silent = analyse(&vec![0.0; 2 * RATE as usize * 5]);
        assert_eq!(
            (silent.brightness_hz, silent.low_end_db),
            (0.0, LOW_END_FLOOR_DB)
        );
        assert!(silent.end.silence_ms.iter().all(Option::is_none));
        assert!(silent.end.summary.is_none());
    }

    /// The silence edges (the first and the last frame audible at each gain step) are the
    /// frames a plain look at every frame finds, however the audio is cut into calls:
    /// frames split across calls, and the edge pass's chunks cut anywhere.
    #[test]
    fn the_silence_edges_are_the_frames_a_per_frame_look_finds() {
        // Noise under an envelope: a swell from far below the lowest threshold, a body
        // with a short deep dip, a fade back down, then digital silence. Every step is
        // crossed on the way up and down, some of them more than once.
        let mut x: u32 = 7;
        let envelope_db = |t: f64| match t {
            t if t < 2.0 => -110.0 + 55.0 * t,
            t if (4.0..4.05).contains(&t) => -70.0,
            t if t < 6.0 => 0.0,
            t if t < 10.0 => -110.0 * (t - 6.0) / 4.0,
            _ => f64::NEG_INFINITY,
        };
        let frames = 12 * RATE as usize;
        let audio: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let gain = 0.8 * 10f64.powf(envelope_db(n as f64 / RATE as f64) / 20.0);
                let mut sample = || {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((x >> 8) as f64 / (1u32 << 24) as f64 * 2.0 - 1.0) * gain
                };
                [sample() as f32, sample() as f32]
            })
            .collect();

        let thresholds: Vec<f64> = (0..EDGE_STEPS)
            .map(|k| SILENCE_THRESHOLD / 10f64.powf((k as f64 - EDGE_GAIN_SPAN_DB as f64) / 20.0))
            .collect();
        let peaks: Vec<f64> = audio
            .chunks(2)
            .map(|frame| {
                frame
                    .iter()
                    .fold(0.0f64, |peak, &s| peak.max((s as f64).abs()))
            })
            .collect();
        let total = peaks.len() as u64;
        let ms = |frames: u64| (frames as f64 * 1000.0 / RATE as f64).round() as u32;
        let lead: Vec<Option<u32>> = thresholds
            .iter()
            .map(|&t| peaks.iter().position(|&p| p > t).map(|f| ms(f as u64)))
            .collect();
        let trail: Vec<Option<u32>> = thresholds
            .iter()
            .map(|&t| {
                peaks
                    .iter()
                    .rposition(|&p| p > t)
                    .map(|f| ms(total - f as u64 - 1))
            })
            .collect();
        // The fixture reaches the loudest and the quietest steps.
        assert!(lead[0].is_some() && lead[EDGE_STEPS - 1].is_some());

        for cut in [2 * 4096, 7, 2 * EDGE_CHUNK + 1, 1001] {
            let analysis = analyze_track(RATE, 2, audio.chunks(cut), &AtomicBool::new(false))
                .expect("analysis");
            assert_eq!(analysis.start.silence_ms, lead, "cut {cut}");
            assert_eq!(analysis.end.silence_ms, trail, "cut {cut}");
        }
    }

    /// The stored JSON round-trips exactly, is compact, carries every field,
    /// and garbage does not parse.
    #[test]
    fn the_stored_form_round_trips() {
        assert_eq!(ANALYSIS_VERSION, 1);
        let analysis = analyze_track(
            RATE,
            2,
            decoded(&drums(128.0, 40.0, 0.12, 1)).chunks(8192),
            &AtomicBool::new(false),
        )
        .unwrap();
        let json = analysis.to_json();
        assert_eq!(TrackAnalysis::from_json(&json), Some(analysis.clone()));
        assert!(json.len() < 8 * 1024, "{} bytes", json.len());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        for key in [
            "duration_s",
            "end",
            "start",
            "tempo",
            "energy_db",
            "brightness_hz",
            "low_end_db",
        ] {
            assert!(value.get(key).is_some(), "{key}");
        }
        for key in ["summary", "silence_ms", "levels", "grid", "grid_from_s"] {
            assert!(value["end"].get(key).is_some(), "end.{key}");
        }
        assert!(value["end"]["levels"]["db10"].is_string());
        // Wrong sizes or values are refused, not planned from.
        let mut bad = value.clone();
        bad["end"]["silence_ms"] = serde_json::json!([1, 2, 3]);
        assert!(TrackAnalysis::from_json(&bad.to_string()).is_none());
        let mut bad = value.clone();
        bad["start"]["grid"]["period_s"] = serde_json::json!(-1.0);
        assert!(TrackAnalysis::from_json(&bad.to_string()).is_none());
        let mut bad = value;
        bad["end"]["levels"]["db10"] = serde_json::json!("not base64!");
        assert!(TrackAnalysis::from_json(&bad.to_string()).is_none());
        assert!(TrackAnalysis::from_json("{}").is_none());
    }

    #[test]
    fn analysis_stops_between_blocks_when_cancelled() {
        let audio = cold_open();
        let cancel = AtomicBool::new(false);
        let mut fed = 0;
        let blocks = audio.chunks(8192).inspect(|_| {
            fed += 1;
            if fed == 10 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(
            analyze_track(RATE, 2, blocks, &cancel),
            Err(AnalysisError::Cancelled)
        );
        assert_eq!(fed, 10, "kept reading after the cancel");
        let short = decoded(&tone(2.0, |_| 0.0));
        let never = AtomicBool::new(false);
        assert_eq!(
            analyze_track(RATE, 2, short.chunks(4096), &never),
            Err(AnalysisError::TooShort)
        );
        assert_eq!(
            analyze_track(0, 2, short.chunks(4096), &never).err(),
            Some(AnalysisError::BadFormat)
        );
    }

    /// A long track, synthesized block by block (no whole-track buffer
    /// exists anywhere), keeps the analyzer's memory bounded: it grows only
    /// with the tempo flux until `MAX_TEMPO_S`, then not at all.
    #[test]
    fn memory_stays_bounded_on_a_long_track() {
        let rate = 8000u32;
        let mut analyzer = TrackAnalyzer::new(rate, 1).unwrap();
        let mut n: u64 = 0;
        let mut feed = |analyzer: &mut TrackAnalyzer, seconds: f64| {
            let until = n + (seconds * rate as f64) as u64;
            let mut block = Vec::with_capacity(4000);
            while n < until {
                block.clear();
                for _ in 0..4000 {
                    let t = n as f64 / rate as f64;
                    let click = if (t * 2.0).fract() < 0.01 { 0.5 } else { 0.0 };
                    block.push(
                        (0.2 * (2.0 * std::f64::consts::PI * 110.0 * t).sin() + click) as f32,
                    );
                    n += 1;
                }
                analyzer.push(&block);
            }
        };
        feed(&mut analyzer, 300.0);
        let at_5 = analyzer.retained_bytes();
        feed(&mut analyzer, 300.0);
        let at_10 = analyzer.retained_bytes();
        // Flux: two f32 per 8 ms hop, ~1 KB/s, with Vec doubling.
        assert!(at_10 - at_5 < 1_200_000, "{at_5} -> {at_10}");
        feed(&mut analyzer, MAX_TEMPO_S - 600.0 + 30.0);
        let capped = analyzer.retained_bytes();
        feed(&mut analyzer, 60.0);
        assert_eq!(analyzer.retained_bytes(), capped, "grew past the tempo cap");
        assert!(capped < 20 * 1024 * 1024, "{capped} bytes");
        let analysis = analyzer.finish().unwrap();
        assert!((analysis.duration_s - (MAX_TEMPO_S + 90.0)).abs() < 1.0);
        assert_eq!(analysis.end.levels.db10.len(), 600);
        assert_eq!(analysis.start.levels.db10.len(), 600);
    }

    #[test]
    fn pcm_buffers_feed_the_analyzer_like_floats() {
        let audio = cold_open();
        let mut floats = TrackAnalyzer::new(RATE, 2).unwrap();
        let mut ints = TrackAnalyzer::new(RATE, 2).unwrap();
        for block in audio.chunks(4096) {
            floats.push_pcm(&PcmBuffer::F32(block.to_vec()));
            let i: Vec<i32> = block
                .iter()
                .map(|&s| (s as f64 * 2_147_483_648.0) as i32)
                .collect();
            ints.push_pcm(&PcmBuffer::I32(i));
        }
        let (f, i) = (floats.finish().unwrap(), ints.finish().unwrap());
        assert_eq!(f.end.summary, i.end.summary);
        assert_eq!(f.start.summary, i.start.summary);
    }
}
