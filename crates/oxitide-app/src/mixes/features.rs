//! What the feature-based mixes (V2-D15) read from a stored analysis, and the distance
//! between two tracks over it. Pure functions over plain values.
//!
//! A stored analysis is 5 to 8 KB of JSON (`oxitide_audio::analysis::TrackAnalysis`);
//! [`MixFeatures::of`] keeps the few numbers the mixes compare, so the JSON is dropped
//! as soon as a row is parsed ([`read`]).
//!
//! # The distance
//!
//! Five terms, each standardised over the library's analysed tracks ([`Scales`]: a
//! term's difference is divided by that feature's standard deviation, so no feature
//! dominates by its units), weighted by the `W_*` constants and averaged over the terms
//! both tracks have:
//!
//! - **tempo**, octave-folded: the distance of `log2(a / b)` to the nearest integer, so
//!   60 and 120 BPM are the same tempo and 90 and 120 are not. A track whose tempo
//!   confidence is under [`MIN_TEMPO_CONFIDENCE`] has no tempo, and the term drops out;
//! - **level**: the mean of the energy curve (dB of the un-gained audio);
//! - **shape**: the energy curve resampled to [`SHAPE_POINTS`] points, its mean removed,
//!   compared point by point (a build-up against a flat track, whatever their levels);
//! - **brightness**: the natural log of the spectral centroid (a ratio of frequencies is
//!   what the ear hears as the same step);
//! - **low end**: `low_end_db` as stored.
//!
//! The ends (`ending`, the opening) are not in the distance: they say how a track
//! starts and stops, not what it sounds like. The flow order uses them (`flow.rs`).
//!
//! Nothing here reads a file, the network or a clock, and no track id leaves the
//! process.

use oxitide_audio::analysis::TrackAnalysis;
use oxitide_audio::automix::EndingKind;

/// Under this tempo confidence (T42's beat-match floor) a track has no tempo.
pub const MIN_TEMPO_CONFIDENCE: f64 = 0.35;
/// The energy curve's shape is resampled to this many points.
pub const SHAPE_POINTS: usize = 16;
/// Energy blocks are floored here before anything is averaged: the stored floor is
/// −120 dB, and a few silent blocks would otherwise outweigh the music.
pub const ENERGY_FLOOR_DB: f64 = -60.0;
/// A centroid under this is read as this (a silent track stores 0 Hz).
const BRIGHTNESS_FLOOR_HZ: f64 = 20.0;

/// The weight of each term of [`distance`].
pub const W_TEMPO: f64 = 1.0;
pub const W_LEVEL: f64 = 1.0;
pub const W_SHAPE: f64 = 0.5;
pub const W_BRIGHTNESS: f64 = 1.0;
pub const W_LOW_END: f64 = 0.75;

/// How a track starts, as the flow order reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub cold_open: bool,
    /// Seconds from the first sound to the body.
    pub intro_s: f64,
    pub lead_silence_s: f64,
    /// The body's level, dB of the un-gained audio.
    pub body_db: f64,
}

/// How a track ends, as the flow order reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Closing {
    pub ending: EndingKind,
    /// Seconds from the fade start to the audible end.
    pub decline_s: f64,
    /// The body's level before the end, dB of the un-gained audio.
    pub body_db: f64,
}

/// The few numbers of one analysis that the mixes compare.
#[derive(Debug, Clone, PartialEq)]
pub struct MixFeatures {
    /// BPM, when the confidence reaches [`MIN_TEMPO_CONFIDENCE`].
    pub tempo: Option<f64>,
    /// The mean of the (floored) energy curve, dB.
    pub level_db: f64,
    /// The energy curve at [`SHAPE_POINTS`] points with its mean removed, dB.
    pub shape: [f32; SHAPE_POINTS],
    /// `ln` of the spectral centroid in Hz.
    pub brightness: f64,
    pub low_end_db: f64,
    /// `None` when the end was too short or silent to summarise.
    pub closing: Option<Closing>,
    /// `None` when the start was too short or silent to summarise.
    pub opening: Option<Opening>,
}

impl MixFeatures {
    /// The features of one analysis.
    pub fn of(analysis: &TrackAnalysis) -> MixFeatures {
        let energy: Vec<f64> = analysis
            .energy_db
            .iter()
            .map(|db| f64::from(*db).max(ENERGY_FLOOR_DB))
            .collect();
        let level_db = if energy.is_empty() {
            ENERGY_FLOOR_DB
        } else {
            energy.iter().sum::<f64>() / energy.len() as f64
        };
        MixFeatures {
            tempo: analysis
                .tempo
                .as_ref()
                .filter(|tempo| {
                    tempo.confidence >= MIN_TEMPO_CONFIDENCE
                        && tempo.bpm.is_finite()
                        && tempo.bpm > 0.0
                })
                .map(|tempo| tempo.bpm),
            level_db,
            shape: shape_of(&energy),
            brightness: analysis.brightness_hz.max(BRIGHTNESS_FLOOR_HZ).ln(),
            low_end_db: analysis.low_end_db,
            closing: analysis.end.summary.as_ref().map(|end| Closing {
                ending: end.ending,
                decline_s: end.decline_s,
                body_db: end.body_db,
            }),
            opening: analysis.start.summary.as_ref().map(|start| Opening {
                cold_open: start.cold_open,
                intro_s: start.intro_s,
                lead_silence_s: start.lead_silence_s,
                body_db: start.body_db,
            }),
        }
    }

    /// Parses one stored row; `None` when it does not parse or is not a valid analysis.
    pub fn from_json(json: &str) -> Option<MixFeatures> {
        TrackAnalysis::from_json(json).map(|analysis| MixFeatures::of(&analysis))
    }
}

/// `energy` (already floored) at [`SHAPE_POINTS`] points, each the mean of its share of
/// the blocks (a curve shorter than the points repeats its blocks), then the mean of the
/// points removed. All zero for an empty curve.
pub fn shape_of(energy: &[f64]) -> [f32; SHAPE_POINTS] {
    let mut points = [0.0_f64; SHAPE_POINTS];
    if energy.is_empty() {
        return [0.0; SHAPE_POINTS];
    }
    let n = energy.len();
    for (i, point) in points.iter_mut().enumerate() {
        // `from < n` because `i < SHAPE_POINTS`, and `to <= n`.
        let from = i * n / SHAPE_POINTS;
        let to = ((i + 1) * n / SHAPE_POINTS).max(from + 1);
        let share = &energy[from..to];
        *point = share.iter().sum::<f64>() / share.len() as f64;
    }
    let mean = points.iter().sum::<f64>() / SHAPE_POINTS as f64;
    points.map(|point| (point - mean) as f32)
}

/// The octave-folded distance of two tempos, in octaves (0 to 0.5): how far `log2(a / b)`
/// is from the nearest integer.
pub fn folded_octaves(a: f64, b: f64) -> f64 {
    let ratio = (a / b).log2();
    (ratio - ratio.round()).abs()
}

/// Where a tempo sits within its octave, 0 to 1 (`log2(bpm)` modulo 1).
fn octave_position(bpm: f64) -> f64 {
    bpm.log2().rem_euclid(1.0)
}

/// Each term's standard deviation over the library's analysed tracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scales {
    /// Octaves: the root-mean-square folded distance of each tempo to the library's
    /// circular mean tempo position.
    pub tempo: f64,
    pub level: f64,
    /// Pooled over every point of every shape (each shape has mean 0).
    pub shape: f64,
    pub brightness: f64,
    pub low_end: f64,
}

/// A deviation this small is no spread at all: the term is then compared unscaled, so
/// a library of identical values neither divides by zero nor magnifies rounding.
const MIN_SCALE: f64 = 1e-6;

impl Scales {
    /// The scales of a set of tracks. Each one is at least a tiny positive number.
    pub fn of<'a>(tracks: impl IntoIterator<Item = &'a MixFeatures>) -> Scales {
        let tracks: Vec<&MixFeatures> = tracks.into_iter().collect();
        let sd = |values: &mut dyn Iterator<Item = f64>| -> f64 {
            let values: Vec<f64> = values.collect();
            if values.len() < 2 {
                return 1.0;
            }
            let mean = values.iter().sum::<f64>() / values.len() as f64;
            let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
            floor_scale(var.sqrt())
        };
        let tempos: Vec<f64> = tracks.iter().filter_map(|t| t.tempo).collect();
        let tempo = if tempos.len() < 2 {
            1.0
        } else {
            let (sin, cos) = tempos.iter().fold((0.0, 0.0), |(s, c), bpm| {
                let angle = std::f64::consts::TAU * octave_position(*bpm);
                (s + angle.sin(), c + angle.cos())
            });
            let centre = (sin.atan2(cos) / std::f64::consts::TAU).rem_euclid(1.0);
            let mean_sq = tempos
                .iter()
                .map(|bpm| {
                    let d = (octave_position(*bpm) - centre).rem_euclid(1.0);
                    d.min(1.0 - d).powi(2)
                })
                .sum::<f64>()
                / tempos.len() as f64;
            floor_scale(mean_sq.sqrt())
        };
        let shape = {
            let count = tracks.len() * SHAPE_POINTS;
            if tracks.len() < 2 {
                1.0
            } else {
                let sum_sq: f64 = tracks
                    .iter()
                    .flat_map(|t| t.shape.iter())
                    .map(|v| f64::from(*v).powi(2))
                    .sum();
                floor_scale((sum_sq / count as f64).sqrt())
            }
        };
        Scales {
            tempo,
            level: sd(&mut tracks.iter().map(|t| t.level_db)),
            shape,
            brightness: sd(&mut tracks.iter().map(|t| t.brightness)),
            low_end: sd(&mut tracks.iter().map(|t| t.low_end_db)),
        }
    }
}

impl Default for Scales {
    fn default() -> Self {
        Scales {
            tempo: 1.0,
            level: 1.0,
            shape: 1.0,
            brightness: 1.0,
            low_end: 1.0,
        }
    }
}

fn floor_scale(value: f64) -> f64 {
    if value.is_finite() && value > MIN_SCALE {
        value
    } else {
        1.0
    }
}

/// The distance between two tracks: the weighted root-mean-square of the standardised
/// differences of the terms both have (see the module doc). Symmetric, zero for a track
/// and itself, never negative.
pub fn distance(a: &MixFeatures, b: &MixFeatures, scales: &Scales) -> f64 {
    let mut sum = 0.0;
    let mut weights = 0.0;
    let mut add = |weight: f64, scaled: f64| {
        sum += weight * scaled * scaled;
        weights += weight;
    };
    if let (Some(x), Some(y)) = (a.tempo, b.tempo) {
        add(W_TEMPO, folded_octaves(x, y) / scales.tempo);
    }
    add(W_LEVEL, (a.level_db - b.level_db) / scales.level);
    let shape_sq = a
        .shape
        .iter()
        .zip(&b.shape)
        .map(|(x, y)| f64::from(x - y).powi(2))
        .sum::<f64>()
        / SHAPE_POINTS as f64;
    add(W_SHAPE, shape_sq.sqrt() / scales.shape);
    add(
        W_BRIGHTNESS,
        (a.brightness - b.brightness) / scales.brightness,
    );
    add(W_LOW_END, (a.low_end_db - b.low_end_db) / scales.low_end);
    if weights <= 0.0 {
        return 0.0;
    }
    (sum / weights).sqrt()
}

/// Every current-version analysis of the index, parsed, in track-id order. A row that
/// does not parse is skipped (the analysis job writes another one when its version
/// moves). Returns the rows read (parsed or not) and the features. Blocking: the mixes'
/// thread.
pub fn read(
    index: &oxitide_local::index::Index,
) -> Result<(u64, Vec<(String, MixFeatures)>), String> {
    let mut features: Vec<(String, MixFeatures)> = Vec::new();
    let rows = oxitide_local::analysis::for_each_stored(
        index,
        oxitide_audio::analysis::ANALYSIS_VERSION,
        |track, json| {
            if let Some(parsed) = MixFeatures::from_json(json) {
                features.push((track.to_owned(), parsed));
            }
        },
    )
    .map_err(|error| error.to_string())?;
    Ok((rows, features))
}

#[cfg(test)]
pub(crate) mod tests;
