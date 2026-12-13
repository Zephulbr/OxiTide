//! Song structure from a `TrackMap` (spec §5): bars, how strong a boundary
//! each bar start is (a cue point's quality), the phrase grid, and how the
//! track opens and ends. Pure and cheap: derived from the map's per-beat
//! summaries, never from audio, so it can be recomputed at plan time.

use serde::{Deserialize, Serialize};

use super::map::{TrackMap, LOUDNESS_STEP_S};

/// Bars on either side compared for a bar's novelty.
const NOVELTY_BARS: usize = 4;
/// A beat counts as steady at this rhythm confidence.
pub const STEADY_CONF: f32 = 0.6;
/// Ending/opening thresholds (dB under the body, seconds).
const BODY_EDGE_DB: f32 = 4.0;
const QUIET_DB: f32 = 16.0;
const ENTRY_DB: f32 = 6.0;
const HARD_STOP_S: f64 = 0.75;
const FADE_MIN_S: f64 = 4.0;
const FADE_DROP_DB: f32 = 12.0;
const COLD_S: f64 = 0.15;
const FADE_IN_S: f64 = 3.0;
const AMBIENT_S: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndingKind {
    /// Under 0.75 s from body level to silence.
    HardStop,
    /// A long, steady decline into silence.
    FadeOut,
    /// A final hit decaying.
    RingOut,
    /// The level drops, then holds (a voice or an instrument left alone).
    Sparse,
    /// The beat runs at body level to the end (loopable).
    BeatOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    /// At body level within 150 ms.
    Cold,
    /// A steady beat from the start.
    BeatIntro,
    /// No steady beat for the first 8 s.
    Ambient,
    /// A rise of 3 s or more to the body level.
    FadeIn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ending {
    pub kind: EndingKind,
    /// Where the body ends (the level stays ≥ 4 dB under the body after).
    pub body_end_s: f64,
    /// Where the level has fallen 16 dB under the body.
    pub quiet_s: f64,
    pub last_audible_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub kind: OpeningKind,
    pub first_audible_s: f64,
    /// Where the level first reaches 6 dB under the body.
    pub entry_s: f64,
    /// First steady downbeat (a unit index), if any.
    pub first_downbeat: Option<usize>,
}

/// One bar: its first unit (a downbeat), its strength as a boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub unit: usize,
    pub t: f64,
    pub beats: usize,
    /// Mean rhythm confidence of the bar's beats.
    pub conf: f32,
    /// Loudness of the bar (dB).
    pub loud_db: f32,
    /// Low-band (sub + low) energy share, dB.
    pub low_db: f32,
    /// Novelty: change from the bars before to the bars after (≥ 0).
    pub novelty: f32,
    /// 0..1: how good a cue point this bar start is (novelty, phrase grid,
    /// energy change).
    pub strength: f32,
    pub vocal: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    pub bars: Vec<Bar>,
    /// Bars between phrase starts (8 or 4) and the grid's phase (bar index).
    pub phrase_bars: usize,
    pub phrase_phase: usize,
    pub body_end_db: f32,
    pub body_start_db: f32,
    pub ending: Ending,
    pub opening: Opening,
}

fn percentile(mut v: Vec<f32>, q: f64) -> f32 {
    if v.is_empty() {
        return -70.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// A track's level from `entry_s` on: the 75th percentile of its momentary
/// loudness over the minute from 2 s after it. From the first audible moment
/// this is `Structure::body_start_db`; a later entry joins the music where it
/// is, louder or quieter than the opening.
pub fn level_from_db(map: &TrackMap, entry_s: f64) -> f32 {
    let from = entry_s.max(map.first_audible_s) + 2.0;
    percentile(loudness_between(map, from, from + 58.0), 0.75)
}

fn loudness_between(map: &TrackMap, from: f64, to: f64) -> Vec<f32> {
    let a = (from / LOUDNESS_STEP_S).max(0.0) as usize;
    let b = ((to / LOUDNESS_STEP_S) as usize).min(map.loudness_db.len());
    map.loudness_db
        .get(a..b)
        .map(<[f32]>::to_vec)
        .unwrap_or_default()
}

fn db_mean(values: impl Iterator<Item = f32>) -> f32 {
    let (mut sum, mut n) = (0.0f64, 0usize);
    for v in values {
        sum += 10f64.powf(v as f64 / 10.0);
        n += 1;
    }
    if n == 0 {
        -70.0
    } else {
        (10.0 * (sum / n as f64).max(1e-12).log10()) as f32
    }
}

/// Per-bar feature vector for novelty: MFCC (scaled), chroma, loudness,
/// onset, low-band share.
fn bar_features(map: &TrackMap, from: usize, to: usize) -> Vec<f32> {
    let units = &map.units[from..to.max(from + 1).min(map.units.len())];
    let n = units.len().max(1) as f32;
    let mut v = vec![0f32; 13 + 12 + 3];
    for u in units {
        for (i, m) in u.mfcc.iter().enumerate() {
            v[i] += m / n;
        }
        for (i, c) in u.chroma.iter().enumerate() {
            v[13 + i] += c / n;
        }
        v[25] += u.loud_db / n;
        v[26] += u.onset / n;
        v[27] += (u.bands_db[0].max(u.bands_db[1]) - u.loud_db) / n;
    }
    v
}

fn bars_of(map: &TrackMap) -> Vec<(usize, usize)> {
    // Bar starts: real downbeats; a bar runs to the next one.
    let starts: Vec<usize> = map
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| u.real && u.downbeat)
        .map(|(i, _)| i)
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(k, &s)| (s, starts.get(k + 1).copied().unwrap_or(map.units.len())))
        .collect()
}

/// Analyse the structure of a mapped track.
pub fn analyse(map: &TrackMap) -> Structure {
    let spans = bars_of(map);
    let feats: Vec<Vec<f32>> = spans
        .iter()
        .map(|&(a, b)| bar_features(map, a, b))
        .collect();
    // Standardise each feature dimension over the track.
    let dims = feats.first().map_or(0, Vec::len);
    let mut mean = vec![0f32; dims];
    let mut sd = vec![0f32; dims];
    for f in &feats {
        for d in 0..dims {
            mean[d] += f[d] / feats.len() as f32;
        }
    }
    for f in &feats {
        for d in 0..dims {
            sd[d] += (f[d] - mean[d]).powi(2) / feats.len() as f32;
        }
    }
    for s in &mut sd {
        *s = s.sqrt().max(1e-3);
    }
    let z: Vec<Vec<f32>> = feats
        .iter()
        .map(|f| (0..dims).map(|d| (f[d] - mean[d]) / sd[d]).collect())
        .collect();
    let novelty: Vec<f32> = (0..spans.len())
        .map(|b| {
            if b == 0 || z.is_empty() {
                return 0.0;
            }
            let lo = b.saturating_sub(NOVELTY_BARS);
            let hi = (b + NOVELTY_BARS).min(z.len());
            let avg = |r: std::ops::Range<usize>| -> Vec<f32> {
                let n = r.len().max(1) as f32;
                let mut v = vec![0f32; dims];
                for i in r {
                    for d in 0..dims {
                        v[d] += z[i][d] / n;
                    }
                }
                v
            };
            let (before, after) = (avg(lo..b), avg(b..hi));
            before
                .iter()
                .zip(&after)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
                .sqrt()
        })
        .collect();
    // Phrase grid: the period (8, else 4) and phase whose bars carry the most
    // novelty.
    let (phrase_bars, phrase_phase) = [8usize, 4]
        .iter()
        .flat_map(|&p| (0..p).map(move |ph| (p, ph)))
        .max_by(|&(p1, ph1), &(p2, ph2)| {
            let score = |p: usize, ph: usize| -> f32 {
                let on: Vec<f32> = novelty
                    .iter()
                    .enumerate()
                    .filter(|(b, _)| b % p == ph)
                    .map(|(_, &v)| v)
                    .collect();
                if on.is_empty() {
                    0.0
                } else {
                    on.iter().sum::<f32>() / on.len() as f32
                }
            };
            // Prefer 8-bar phrases on a near tie (DJ practice).
            let bias = |p: usize| if p == 8 { 1.05 } else { 1.0 };
            (score(p1, ph1) * bias(p1)).total_cmp(&(score(p2, ph2) * bias(p2)))
        })
        .unwrap_or((8, 0));
    // Normalise by the track's 90th-percentile novelty, not its single
    // largest change (often the intro's end), so ordinary section changes
    // read as strong boundaries.
    let nov_max = {
        let mut v = novelty.clone();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(((v.len().max(1) - 1) as f64 * 0.9) as usize)
            .copied()
            .unwrap_or(0.0)
            .max(1e-6)
    };
    let bars: Vec<Bar> = spans
        .iter()
        .enumerate()
        .map(|(b, &(from, to))| {
            let units = &map.units[from..to.min(map.units.len())];
            let loud = db_mean(units.iter().map(|u| u.loud_db));
            let low = db_mean(units.iter().map(|u| u.bands_db[0].max(u.bands_db[1])));
            let conf = units.iter().map(|u| u.conf).sum::<f32>() / units.len().max(1) as f32;
            let prev_loud = b
                .checked_sub(2)
                .map(|p| db_mean(map.units[spans[p].0..from].iter().map(|u| u.loud_db)))
                .unwrap_or(loud);
            let energy_change = ((loud - prev_loud).abs() / 6.0).min(1.0);
            let grid = if b % phrase_bars == phrase_phase {
                1.0
            } else if b % 4 == phrase_phase % 4 {
                0.5
            } else {
                0.0
            };
            let strength = 0.5 * (novelty[b] / nov_max).min(1.0) + 0.3 * grid + 0.2 * energy_change;
            Bar {
                unit: from,
                t: map.units[from].t,
                beats: to - from,
                conf,
                loud_db: loud,
                low_db: low - loud,
                novelty: novelty[b],
                strength: strength.clamp(0.0, 1.0),
                vocal: units.iter().map(|u| u.vocal).sum::<f32>() / units.len().max(1) as f32,
            }
        })
        .collect();

    let body_end_db = percentile(
        loudness_between(map, map.last_audible_s - 60.0, map.last_audible_s - 5.0),
        0.75,
    );
    let body_start_db = level_from_db(map, map.first_audible_s);
    let ending = ending_of(map, body_end_db);
    let opening = opening_of(map, body_start_db);
    Structure {
        bars,
        phrase_bars,
        phrase_phase,
        body_end_db,
        body_start_db,
        ending,
        opening,
    }
}

fn ending_of(map: &TrackMap, body: f32) -> Ending {
    let last = map.last_audible_s;
    let step = LOUDNESS_STEP_S;
    let at = |t: f64| map.loudness_at(t);
    // The body's end: scanning back from the last audible moment, the last
    // time the level is within BODY_EDGE_DB of the body.
    let mut body_end = last;
    let mut t = last;
    while t > map.first_audible_s {
        if at(t) >= body - BODY_EDGE_DB {
            body_end = t;
            break;
        }
        t -= step;
    }
    let mut quiet = last;
    let mut t = body_end;
    while t < last {
        if at(t) < body - QUIET_DB {
            quiet = t;
            break;
        }
        t += step;
    }
    let decline = last - body_end;
    let kind = if decline < HARD_STOP_S {
        // Body level to the end: a beat outro when the beat is steady there.
        let i = map.unit_at(body_end - 1.0);
        let steady = map.units[i.saturating_sub(8)..=i]
            .iter()
            .filter(|u| u.real && u.conf >= STEADY_CONF)
            .count()
            >= 6;
        if steady {
            EndingKind::BeatOut
        } else {
            EndingKind::HardStop
        }
    } else {
        // Slope after the body's end: a steady fall is a fade, a level that
        // drops and holds is sparse, a quick fall then a tail is a ring-out.
        let fall = at(body_end) - at((body_end + decline * 0.8).min(last));
        let early = at(body_end) - at((body_end + 0.75).min(last));
        if decline >= FADE_MIN_S && fall >= FADE_DROP_DB && early < 6.0 {
            EndingKind::FadeOut
        } else if early >= 6.0 {
            EndingKind::RingOut
        } else {
            EndingKind::Sparse
        }
    };
    Ending {
        kind,
        body_end_s: body_end,
        quiet_s: quiet,
        last_audible_s: last,
    }
}

fn opening_of(map: &TrackMap, body: f32) -> Opening {
    let first = map.first_audible_s;
    let step = LOUDNESS_STEP_S;
    let mut entry = first;
    let mut t = first;
    while t < map.duration_s {
        if map.loudness_at(t) >= body - ENTRY_DB {
            entry = t;
            break;
        }
        t += step;
    }
    let first_downbeat = map
        .units
        .iter()
        .position(|u| u.real && u.downbeat && u.conf >= STEADY_CONF && u.t >= first - 0.05);
    let steady_soon = map
        .units
        .iter()
        .filter(|u| u.t < first + AMBIENT_S && u.real && u.conf >= STEADY_CONF)
        .count()
        >= 6;
    let kind = if entry - first <= COLD_S {
        OpeningKind::Cold
    } else if entry - first >= FADE_IN_S && !steady_soon {
        OpeningKind::FadeIn
    } else if !steady_soon {
        OpeningKind::Ambient
    } else {
        OpeningKind::BeatIntro
    };
    Opening {
        kind,
        first_audible_s: first,
        entry_s: entry,
        first_downbeat,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::automix2::map::{BeatUnit, TrackMap, MAP_VERSION};

    /// A synthetic map: `secs` long at `bpm`, 4/4, sections every
    /// `section_bars` bars alternating timbre, a loudness curve given per
    /// second by `level`.
    pub(crate) fn synthetic_map(
        secs: f64,
        bpm: f64,
        section_bars: usize,
        level: impl Fn(f64) -> f32,
    ) -> TrackMap {
        let period = 60.0 / bpm;
        let mut units = Vec::new();
        let mut t = 0.5;
        let mut i = 0usize;
        while t < secs - 0.5 {
            let bar = i / 4;
            let section = bar / section_bars;
            let mut mfcc = [0f32; 13];
            let even = section.is_multiple_of(2);
            mfcc[0] = if even { 10.0 } else { -10.0 };
            let mut chroma = [0f32; 12];
            chroma[if even { 0 } else { 7 }] = 1.0;
            let loud = level(t);
            units.push(BeatUnit {
                t,
                dur: period,
                real: true,
                downbeat: i.is_multiple_of(4),
                conf: 0.95,
                downbeat_conf: 0.9,
                loud_db: loud,
                bands_db: [loud - 8.0, loud - 4.0, loud - 6.0, loud - 9.0, loud - 14.0],
                onset: 1.0,
                attack: 2.0,
                chroma,
                mfcc,
                vocal: 0.0,
                peaks: vec![[220.0, 1.0]],
            });
            t += period;
            i += 1;
        }
        let steps = (secs / LOUDNESS_STEP_S) as usize + 1;
        TrackMap {
            version: MAP_VERSION,
            model: "test".into(),
            duration_s: secs,
            source_rate: 44_100,
            channels: 2,
            first_audible_s: 0.0,
            last_audible_s: secs,
            loudness_db: (0..steps)
                .map(|k| level(k as f64 * LOUDNESS_STEP_S))
                .collect(),
            tempo_bpm: bpm,
            steadiness: 1.0,
            beat_coverage: 1.0,
            beat_confidence: 0.95,
            vocals: true,
            units,
        }
    }

    #[test]
    fn section_changes_are_the_strongest_bars_and_set_the_phrase_grid() {
        let map = synthetic_map(120.0, 120.0, 8, |_| -10.0);
        let s = analyse(&map);
        assert_eq!(s.phrase_bars, 8);
        // Sections start every 8 bars: those bars carry the novelty.
        let strong: Vec<usize> = s
            .bars
            .iter()
            .enumerate()
            .filter(|(_, b)| b.strength > 0.6)
            .map(|(i, _)| i)
            .collect();
        assert!(strong.iter().all(|b| b % 8 == 0), "{strong:?}");
        assert!(strong.len() >= 5, "{strong:?}");
    }

    #[test]
    fn endings_are_told_apart() {
        let fade = synthetic_map(120.0, 120.0, 8, |t| {
            if t < 100.0 {
                -10.0
            } else {
                -10.0 - (t - 100.0) as f32 * 3.0
            }
        });
        assert_eq!(analyse(&fade).ending.kind, EndingKind::FadeOut);
        // A hard stop at 110 s with a steady beat to the end: a beat outro.
        let mut stop = synthetic_map(110.0, 120.0, 8, |_| -10.0);
        stop.last_audible_s = 110.0;
        assert_eq!(analyse(&stop).ending.kind, EndingKind::BeatOut);
        // A final hit dying away fast.
        let ring = synthetic_map(120.0, 120.0, 8, |t| {
            if t < 112.0 {
                -10.0
            } else {
                -10.0 - 9.0 - (t - 112.0) as f32 * 4.0
            }
        });
        assert_eq!(analyse(&ring).ending.kind, EndingKind::RingOut);
    }

    #[test]
    fn openings_are_told_apart() {
        // At body level from its first moment: cold, whatever the beat does.
        let cold = synthetic_map(120.0, 120.0, 8, |_| -10.0);
        assert_eq!(analyse(&cold).opening.kind, OpeningKind::Cold);
        let fade_in = {
            let mut m = synthetic_map(120.0, 120.0, 8, |t| {
                if t < 6.0 {
                    -40.0 + t as f32 * 5.0
                } else {
                    -10.0
                }
            });
            // No steady beat during the rise.
            for u in m.units.iter_mut().filter(|u| u.t < 9.0) {
                u.conf = 0.1;
            }
            m
        };
        assert_eq!(analyse(&fade_in).opening.kind, OpeningKind::FadeIn);
    }
}
