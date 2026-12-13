//! The planner (AM2-D5, AM2-D6, spec §6): candidates × recipes, each scored
//! by the scorecard's terms predicted from the two maps; the best become
//! `TransitionScript`s for the renderer (and the verify step).
//!
//! Output time 0 is where AutoMix2 starts to touch the outgoing track (its
//! tempo glide, or the overlap); before it the outgoing track plays as it is.
//! Lanes and markers are in output seconds.

use serde::{Deserialize, Serialize};

use super::dsp::{Lane, HP_OFF_HZ, KILL_DB, LP_OFF_HZ};
use super::map::TrackMap;
use super::score::{dissonance_sets, own_dissonance};
use super::stretch::TimeMap;
use super::structure::{level_from_db, EndingKind, Structure, STEADY_CONF};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intensity {
    Subtle,
    #[default]
    Balanced,
    Bold,
}

/// What an intensity allows (spec §4).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_bars: usize,
    pub max_overlap_s: f64,
    /// Body seconds of the outgoing track a plan may drop.
    pub cut_budget_s: f64,
    /// Bars of the incoming intro a plan may skip.
    pub skip_bars: usize,
    /// Largest tempo change of the outgoing track (fraction).
    pub glide: f64,
    pub echo: bool,
}

impl Intensity {
    pub fn limits(self) -> Limits {
        match self {
            Intensity::Subtle => Limits {
                max_bars: 8,
                max_overlap_s: 12.0,
                cut_budget_s: 0.0,
                skip_bars: 2,
                glide: 0.04,
                echo: false,
            },
            Intensity::Balanced => Limits {
                max_bars: 16,
                max_overlap_s: 30.0,
                cut_budget_s: 30.0,
                skip_bars: 16,
                glide: 0.06,
                echo: true,
            },
            Intensity::Bold => Limits {
                max_bars: 32,
                max_overlap_s: 60.0,
                cut_budget_s: 60.0,
                skip_bars: 32,
                glide: 0.08,
                echo: true,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recipe {
    PhraseBlend,
    CutOnTheOne,
    EchoOut,
    FilterHandoff,
    BeatSegue,
    LongFade,
}

/// One deck's automation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckLanes {
    pub gain_db: Lane,
    pub low_db: Lane,
    pub mid_db: Lane,
    pub high_db: Lane,
    pub hp_hz: Lane,
    pub lp_hz: Lane,
}

impl DeckLanes {
    pub fn unity() -> Self {
        Self {
            gain_db: Lane::constant(0.0),
            low_db: Lane::constant(0.0),
            mid_db: Lane::constant(0.0),
            high_db: Lane::constant(0.0),
            hp_hz: Lane::constant(HP_OFF_HZ),
            lp_hz: Lane::constant(LP_OFF_HZ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EchoSpec {
    pub delay_s: f64,
    pub feedback: f64,
    pub send: Lane,
    pub hp_hz: Lane,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionScript {
    pub recipe: Recipe,
    /// The outgoing position at output time 0.
    pub a_start_s: f64,
    /// Output time → outgoing position (seconds on its own timeline).
    pub a_map: TimeMap,
    /// After this the outgoing dry signal is silent (its echo may ring on).
    pub a_end_t: f64,
    /// The incoming track starts at this output time, at `b_entry_s`.
    pub b_start_t: f64,
    pub b_entry_s: f64,
    /// After this the incoming track plays untouched.
    pub end_t: f64,
    /// Output span where both decks sound.
    pub overlap: (f64, f64),
    pub a: DeckLanes,
    pub b: DeckLanes,
    pub echo: Option<EchoSpec>,
    pub report: PlanReport,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanReport {
    pub recipe: String,
    /// Outgoing position where the overlap (or the cut) starts.
    pub exit_s: f64,
    pub entry_s: f64,
    pub overlap_s: f64,
    pub bars: Option<usize>,
    /// Tempo change of the outgoing track at the overlap, percent.
    pub glide_pct: f64,
    pub cost: f64,
    pub terms: Vec<(String, f64)>,
    pub why: String,
    pub candidates: usize,
}

/// Everything the planner looks at.
pub struct PlanInput<'a> {
    pub a: &'a TrackMap,
    pub sa: &'a Structure,
    pub b: &'a TrackMap,
    pub sb: &'a Structure,
    pub intensity: Intensity,
    /// Outgoing positions before this must play untouched (the engine's
    /// hold-back limit).
    pub a_earliest_s: f64,
    /// Latest incoming entry position allowed.
    pub b_latest_entry_s: f64,
    /// The most recent recipes, newest first (variety, AM2-D11).
    pub recent: &'a [Recipe],
}

/// A planned candidate with its predicted cost.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub script: TransitionScript,
    pub cost: f64,
}

const BLEND_LENGTHS: [usize; 4] = [4, 8, 16, 32];
const MIN_REGION_STEADY: f64 = 0.8;
const GLIDE_BARS: usize = 8;
/// Prediction grid.
const STEP_S: f64 = 0.1;
/// B starts with a short fade so a mid-waveform start never clicks.
const START_FADE_S: f64 = 0.01;

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Real beats (unit times) in `[from, to)`.
fn beats_in(map: &TrackMap, from: f64, to: f64) -> Vec<f64> {
    map.units
        .iter()
        .filter(|u| u.real && u.t >= from - 1e-6 && u.t < to - 1e-6)
        .map(|u| u.t)
        .collect()
}

/// Share of the units in `[from, to)` that are steady tracked beats.
fn steady_share(map: &TrackMap, from: f64, to: f64) -> f64 {
    let units: Vec<_> = map
        .units
        .iter()
        .filter(|u| u.t >= from && u.t < to)
        .collect();
    if units.is_empty() {
        return 0.0;
    }
    units
        .iter()
        .filter(|u| u.real && u.conf >= STEADY_CONF)
        .count() as f64
        / units.len() as f64
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn ibi(map: &TrackMap, from: f64, to: f64) -> f64 {
    let b = beats_in(map, from, to);
    median(b.windows(2).map(|w| w[1] - w[0]).collect())
}

/// The gain that makes the incoming track enter at the level the outgoing
/// one has at the exit (`reference_out_db` against `reference_in_db`), never
/// a boost over 3 dB, at most −9 dB.
fn match_db(inp: &PlanInput, exit_pos: f64, entry_s: f64) -> f64 {
    (reference_out_db(inp.a, inp.sa, exit_pos) - reference_in_db(inp.b, inp.sb, entry_s))
        .clamp(-9.0, 3.0)
}

fn bar_index_at(s: &Structure, t: f64) -> Option<usize> {
    s.bars.iter().position(|b| (b.t - t).abs() < 0.03)
}

fn strength_at(s: &Structure, t: f64) -> f64 {
    bar_index_at(s, t).map_or(0.0, |i| s.bars[i].strength as f64)
}

// ---------------------------------------------------------------- recipes

/// How the two pulses line up in a Phrase Blend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// Beat on beat.
    Same,
    /// The outgoing track runs at twice the incoming tempo: every other
    /// outgoing beat lands on an incoming beat (half-time feel).
    OutDouble,
    /// The outgoing track runs at half the incoming tempo: each outgoing beat
    /// lands on every other incoming beat.
    OutHalf,
}

impl Relation {
    fn label(self) -> &'static str {
        match self {
            Relation::Same => "1:1",
            Relation::OutDouble => "2:1",
            Relation::OutHalf => "1:2",
        }
    }
}

/// Phrase Blend: glide the outgoing track to the incoming tempo, then warp
/// it beat by beat onto the incoming beats for `n_bars`, with an EQ hand-off
/// and a bass swap on the middle downbeat.
fn phrase_blend(
    inp: &PlanInput,
    ka: usize,
    kb: usize,
    n_bars: usize,
    relation: Relation,
) -> Option<TransitionScript> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    let lim = inp.intensity.limits();
    let bar_a = sa.bars.get(ka)?;
    let bar_b = sb.bars.get(kb)?;
    let end_b = sb.bars.get(kb + n_bars)?;
    let (x, y) = (bar_a.t, bar_b.t);
    // Beats of the overlap on each side: the incoming bars decide the count.
    let b_beats: Vec<f64> = beats_in(b, y, end_b.t + 1e-3);
    if b_beats.len() < 4 * n_bars + 1 {
        return None;
    }
    // Outgoing beats needed for the pairing.
    let a_needed = match relation {
        Relation::Same => b_beats.len(),
        Relation::OutDouble => 2 * (b_beats.len() - 1) + 1,
        Relation::OutHalf => (b_beats.len() - 1) / 2 + 1,
    };
    let mut a_beats: Vec<f64> = beats_in(a, x, a.duration_s)
        .into_iter()
        .take(a_needed)
        .collect();
    // A blend that ends on the outgoing track's final bar line needs the
    // downbeat just past its last beat: extrapolate it on the local pulse.
    if a_beats.len() + 1 == a_needed && a_beats.len() >= 8 {
        let n = a_beats.len();
        let period = median(a_beats[n - 8..].windows(2).map(|w| w[1] - w[0]).collect());
        a_beats.push(a_beats[n - 1] + period);
    }
    if a_beats.len() < a_needed {
        return None;
    }
    // (outgoing beat, incoming beat) pairs that must coincide.
    let pairs: Vec<(f64, f64)> = match relation {
        Relation::Same => a_beats
            .iter()
            .copied()
            .zip(b_beats.iter().copied())
            .collect(),
        Relation::OutDouble => (0..b_beats.len())
            .map(|q| (a_beats[2 * q], b_beats[q]))
            .collect(),
        Relation::OutHalf => (0..a_beats.len())
            .map(|q| (a_beats[q], b_beats[2 * q]))
            .collect(),
    };
    let a_end = pairs[pairs.len() - 1].0;
    if steady_share(a, x, a_end) < MIN_REGION_STEADY
        || steady_share(b, y, end_b.t) < MIN_REGION_STEADY
    {
        return None;
    }
    let overlap_s = b_beats[b_beats.len() - 1] - y;
    if overlap_s > lim.max_overlap_s {
        return None;
    }
    // Rate (outgoing seconds per output second) that puts its beats on the
    // incoming beats.
    let (first, last) = (pairs[0], pairs[pairs.len() - 1]);
    let ratio = (last.0 - first.0) / (last.1 - first.1).max(1e-3);
    if (ratio - 1.0).abs() > lim.glide {
        return None;
    }
    // Glide over the bars before the exit, as many as the hold-back allows.
    let glide_from_bar = ka.saturating_sub(GLIDE_BARS);
    let glide_from = sa.bars[glide_from_bar].t.max(inp.a_earliest_s);
    let glide_beats: Vec<f64> = beats_in(a, glide_from, x + 1e-3);
    let mut points: Vec<(f64, f64)> = Vec::new();
    let a_start = glide_beats.first().copied().unwrap_or(x);
    let mut t = 0.0;
    points.push((-120.0, a_start - 120.0));
    points.push((0.0, a_start));
    let n_g = glide_beats.len().saturating_sub(1).max(1) as f64;
    for (i, w) in glide_beats.windows(2).enumerate() {
        let rate = 1.0 + (ratio - 1.0) * smoothstep((i as f64 + 0.5) / n_g);
        t += (w[1] - w[0]) / rate;
        points.push((t, w[1]));
    }
    let t_ov = t;
    for &(a_t, b_t) in pairs.iter().skip(1) {
        points.push((t_ov + (b_t - y), a_t));
    }
    let t_end = t_ov + overlap_s;
    let a_map = TimeMap { points };
    let beat = overlap_s / (b_beats.len() - 1) as f64;
    // The swap: the incoming bar nearest the middle that is strongest.
    let mid_bar = (1..n_bars)
        .max_by(|&i, &j| {
            let score = |k: usize| {
                let s = sb.bars.get(kb + k).map_or(0.0, |b| b.strength) as f64;
                s - ((k as f64 / n_bars as f64) - 0.5).abs()
            };
            score(i).total_cmp(&score(j))
        })
        .unwrap_or(n_bars / 2);
    let t_sw = t_ov + (sb.bars[kb + mid_bar].t - y);
    let both_bass = bar_a.low_db > -14.0 && sb.bars[kb + mid_bar].low_db > -14.0;
    let (sw0, sw1) = if both_bass {
        (t_sw - beat * 0.5, t_sw + beat * 0.5)
    } else {
        (t_sw - beat * 2.0, t_sw + beat * 2.0)
    };
    let m = match_db(inp, x, y);
    let len = t_end - t_ov;
    // A vocal entering on the incoming side: the outgoing mids must be down
    // by then.
    let vocal_in = b
        .units
        .iter()
        .find(|u| u.t >= y && u.t < end_b.t && u.vocal > 0.5)
        .map(|u| t_ov + (u.t - y));
    let a_mid_down = vocal_in.map_or(t_sw, |tv| tv.min(t_sw));
    let a_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (t_ov + 0.75 * len, 0.0),
            (t_end - beat * 4.0, -6.0),
            (t_end, KILL_DB),
        ]),
        low_db: Lane::from(&[(sw0, 0.0), (sw1, KILL_DB)]),
        mid_db: Lane::from(&[
            (a_mid_down - beat, 0.0),
            (t_ov + 0.8 * len, -12.0),
            (t_end, KILL_DB),
        ]),
        high_db: Lane::from(&[
            (t_ov + 0.5 * len, 0.0),
            (t_ov + 0.85 * len, -9.0),
            (t_end, KILL_DB),
        ]),
        ..DeckLanes::unity()
    };
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (t_ov, KILL_DB),
            (t_ov + START_FADE_S, m - 3.0),
            (t_sw, m),
            (t_end, 0.0),
        ]),
        low_db: Lane::from(&[(sw0, KILL_DB), (sw1, 0.0)]),
        mid_db: Lane::from(&[(t_ov, -12.0), (t_sw, -3.0), (t_sw + beat * 4.0, 0.0)]),
        high_db: Lane::from(&[(t_ov, -6.0), (t_ov + 0.25 * len, 0.0)]),
        ..DeckLanes::unity()
    };
    Some(TransitionScript {
        recipe: Recipe::PhraseBlend,
        a_start_s: a_start,
        a_map,
        a_end_t: t_end,
        b_start_t: t_ov,
        b_entry_s: y,
        end_t: t_end.max(t_sw + beat * 4.0) + 0.05,
        overlap: (t_ov, t_end),
        a: a_lanes,
        b: b_lanes,
        echo: None,
        report: PlanReport {
            recipe: "phrase_blend".into(),
            exit_s: x,
            entry_s: y,
            overlap_s,
            bars: Some(n_bars),
            glide_pct: (ratio - 1.0) * 100.0,
            why: relation.label().into(),
            ..Default::default()
        },
    })
}

/// Rate-1 map with output 0 at outgoing position `a_start`.
fn plain_map(a_start: f64) -> TimeMap {
    TimeMap {
        points: vec![
            (-120.0, a_start - 120.0),
            (0.0, a_start),
            (600.0, a_start + 600.0),
        ],
    }
}

/// Cut on the One: the outgoing track plays to a phrase end (gliding to the
/// incoming tempo when it can), the incoming track starts on the next "one".
fn cut_on_the_one(inp: &PlanInput, ka: usize, kb: usize) -> Option<TransitionScript> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    let lim = inp.intensity.limits();
    let x = sa.bars.get(ka)?.t;
    let y = sb.bars.get(kb)?.t;
    if steady_share(a, x - 8.0, x) < MIN_REGION_STEADY
        || steady_share(b, y, y + 8.0) < MIN_REGION_STEADY
    {
        return None;
    }
    let ibi_a = ibi(a, x - 8.0, x);
    let ibi_b = ibi(b, y, y + 8.0);
    if ibi_a <= 0.0 || ibi_b <= 0.0 {
        return None;
    }
    let ratio = ibi_a / ibi_b;
    let glide = (ratio - 1.0).abs() <= lim.glide;
    let start_bar = ka.saturating_sub(if glide { 4 } else { 0 });
    let a_start = sa.bars[start_bar].t.max(inp.a_earliest_s);
    let (a_map, t_cut) = if glide && ka > start_bar {
        let beats = beats_in(a, a_start, x + 1e-3);
        let mut points = vec![(-120.0, a_start - 120.0), (0.0, a_start)];
        let n = beats.len().saturating_sub(1).max(1) as f64;
        let mut t = 0.0;
        for (i, w) in beats.windows(2).enumerate() {
            let rate = 1.0 + (ratio - 1.0) * smoothstep((i as f64 + 0.5) / n);
            t += (w[1] - w[0]) / rate;
            points.push((t, w[1]));
        }
        points.push((t + 30.0, x + 30.0 * ratio));
        (TimeMap { points }, t)
    } else {
        (plain_map(a_start), x - a_start)
    };
    let beat = ibi_b;
    let m = match_db(inp, x, y);
    let a_lanes = DeckLanes {
        gain_db: Lane::from(&[(t_cut, 0.0), (t_cut + beat, KILL_DB)]),
        low_db: Lane::from(&[(t_cut, 0.0), (t_cut + 0.02, KILL_DB)]),
        ..DeckLanes::unity()
    };
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (t_cut, KILL_DB),
            (t_cut + START_FADE_S, m.min(0.0)),
            (t_cut + 8.0 * beat, 0.0),
        ]),
        ..DeckLanes::unity()
    };
    Some(TransitionScript {
        recipe: Recipe::CutOnTheOne,
        a_start_s: a_start,
        a_map,
        a_end_t: t_cut + beat,
        b_start_t: t_cut,
        b_entry_s: y,
        end_t: t_cut + 8.0 * beat + 0.05,
        overlap: (t_cut, t_cut + beat),
        a: a_lanes,
        b: b_lanes,
        echo: None,
        report: PlanReport {
            recipe: "cut_on_the_one".into(),
            exit_s: x,
            entry_s: y,
            overlap_s: beat,
            glide_pct: if glide { (ratio - 1.0) * 100.0 } else { 0.0 },
            ..Default::default()
        },
    })
}

/// Echo Out: the outgoing dry signal cuts on a downbeat into a tempo-synced
/// echo; the incoming track's first downbeat lands on the outgoing grid,
/// on the cut itself ("drops on the one", `bars_after` 0) or a bar later.
fn echo_out(inp: &PlanInput, ka: usize, entry: f64, bars_after: usize) -> Option<TransitionScript> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    let x = sa.bars.get(ka)?.t;
    if steady_share(a, x - 8.0, x) < MIN_REGION_STEADY {
        return None;
    }
    let ibi_a = ibi(a, x - 8.0, x);
    if ibi_a <= 0.0 {
        return None;
    }
    let a_start = (x - 4.0 * ibi_a).max(inp.a_earliest_s);
    let t_x = x - a_start;
    // The incoming track's first downbeat on the outgoing grid, one bar after
    // the cut (its pickup, if any, before it).
    let first_db = sb
        .opening
        .first_downbeat
        .map(|i| b.units[i].t)
        .filter(|&t| t >= entry && t - entry < 4.0);
    let after = 4.0 * ibi_a * bars_after as f64;
    let b_start_t = match first_db {
        Some(db) => t_x + after - (db - entry),
        None => t_x + after.max(ibi_a),
    };
    // A pickup may sound under the last beat before the cut, not earlier.
    if b_start_t < t_x - ibi_a {
        return None;
    }
    let m = match_db(inp, x, entry);
    let a_lanes = DeckLanes {
        gain_db: Lane::from(&[(t_x, 0.0), (t_x + ibi_a / 8.0, KILL_DB)]),
        ..DeckLanes::unity()
    };
    let echo = EchoSpec {
        delay_s: 0.75 * ibi_a,
        feedback: 0.55,
        send: Lane::from(&[(t_x - ibi_a, 0.0), (t_x, 1.0), (t_x + ibi_a / 8.0, 0.0)]),
        hp_hz: Lane::from(&[(t_x, 300.0), (t_x + 16.0 * ibi_a, 2500.0)]),
    };
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (b_start_t, KILL_DB),
            (b_start_t + START_FADE_S, m.min(0.0)),
            (b_start_t + 8.0 * ibi_a, 0.0),
        ]),
        ..DeckLanes::unity()
    };
    let echo_end = t_x + 16.0 * ibi_a;
    Some(TransitionScript {
        recipe: Recipe::EchoOut,
        a_start_s: a_start,
        a_map: plain_map(a_start),
        a_end_t: t_x + ibi_a / 8.0,
        b_start_t,
        b_entry_s: entry,
        end_t: (b_start_t + 8.0 * ibi_a).max(echo_end) + 0.05,
        overlap: (b_start_t, echo_end.max(b_start_t + 0.5)),
        a: a_lanes,
        b: b_lanes,
        echo: Some(echo),
        report: PlanReport {
            recipe: "echo_out".into(),
            exit_s: x,
            entry_s: entry,
            overlap_s: (echo_end - b_start_t).max(0.0),
            ..Default::default()
        },
    })
}

/// Filter Hand-off: the outgoing track closes down through a low-pass while
/// the incoming one opens up through a high-pass, at equal loudness.
fn filter_handoff(inp: &PlanInput, x: f64, len: f64, entry: f64) -> Option<TransitionScript> {
    let a_start = x.max(inp.a_earliest_s);
    let m = match_db(inp, a_start, entry);
    let a_lanes = DeckLanes {
        gain_db: Lane::from(&[(0.7 * len, 0.0), (len, KILL_DB)]),
        lp_hz: Lane::from(&[(0.0, LP_OFF_HZ), (len, 300.0)]),
        ..DeckLanes::unity()
    };
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (0.0, KILL_DB),
            (START_FADE_S, m - 4.0),
            (len, m.min(0.0) * 0.5),
            (len + 4.0, 0.0),
        ]),
        hp_hz: Lane::from(&[(0.0, 1500.0), (0.8 * len, HP_OFF_HZ)]),
        ..DeckLanes::unity()
    };
    Some(TransitionScript {
        recipe: Recipe::FilterHandoff,
        a_start_s: a_start,
        a_map: plain_map(a_start),
        a_end_t: len,
        b_start_t: 0.0,
        b_entry_s: entry,
        end_t: len + 4.05,
        overlap: (0.0, len),
        a: a_lanes,
        b: b_lanes,
        echo: None,
        report: PlanReport {
            recipe: "filter_handoff".into(),
            exit_s: a_start,
            entry_s: entry,
            overlap_s: len,
            ..Default::default()
        },
    })
}

/// Beat Segue: the outgoing ending plays out; the incoming first downbeat
/// lands on the outgoing pulse once the ending has died away.
fn beat_segue(inp: &PlanInput, entry: f64) -> Option<TransitionScript> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    if !matches!(
        sa.ending.kind,
        EndingKind::HardStop | EndingKind::RingOut | EndingKind::Sparse | EndingKind::BeatOut
    ) {
        return None;
    }
    let last_beat = a
        .units
        .iter()
        .rev()
        .find(|u| u.real && u.conf >= STEADY_CONF && u.t <= sa.ending.body_end_s + 0.5)?
        .t;
    let period = ibi(a, last_beat - 10.0, last_beat + 1e-3).max(0.2);
    let quiet = sa.ending.quiet_s.min(last_beat + 8.0).max(last_beat);
    let slots = ((quiet - last_beat) / period).ceil().max(1.0);
    let slot = last_beat + slots * period;
    let a_start = (last_beat - 4.0 * period).max(inp.a_earliest_s);
    let first_db = sb
        .opening
        .first_downbeat
        .map(|i| b.units[i].t)
        .filter(|&t| t >= entry && t - entry < 4.0);
    let b_start_t = match first_db {
        Some(db) => (slot - a_start) - (db - entry),
        None => quiet - a_start,
    };
    if b_start_t < 0.0 {
        return None;
    }
    let a_end_t = sa.ending.last_audible_s - a_start + 0.05;
    // After the ending dies away the incoming track is a fresh start: match it
    // to the outgoing level before the ending, never boosted.
    let m = match_db(inp, last_beat, entry).min(0.0);
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&[
            (b_start_t, KILL_DB),
            (b_start_t + START_FADE_S, m),
            (b_start_t + 6.0, 0.0),
        ]),
        ..DeckLanes::unity()
    };
    Some(TransitionScript {
        recipe: Recipe::BeatSegue,
        a_start_s: a_start,
        a_map: plain_map(a_start),
        a_end_t,
        b_start_t,
        b_entry_s: entry,
        end_t: b_start_t + 6.05,
        overlap: (b_start_t, a_end_t.max(b_start_t)),
        a: DeckLanes::unity(),
        b: b_lanes,
        echo: None,
        report: PlanReport {
            recipe: "beat_segue".into(),
            exit_s: sa.ending.last_audible_s,
            entry_s: entry,
            overlap_s: (a_end_t - b_start_t).max(0.0),
            ..Default::default()
        },
    })
}

/// Long Fade: an equal-loudness fade over `len` seconds with a slight tilt.
fn long_fade(inp: &PlanInput, x: f64, len: f64, entry: f64) -> Option<TransitionScript> {
    let a_start = x.max(inp.a_earliest_s);
    let m = match_db(inp, a_start, entry);
    // Equal-power in amplitude (cos / sin), sampled into the lanes.
    let steps = 12;
    let a_gain: Vec<(f64, f64)> = (0..=steps)
        .map(|i| {
            let u = i as f64 / steps as f64;
            let g = (u * std::f64::consts::FRAC_PI_2).cos();
            (u * len, if g <= 1e-3 { KILL_DB } else { 20.0 * g.log10() })
        })
        .collect();
    let b_gain: Vec<(f64, f64)> = std::iter::once((0.0, KILL_DB))
        .chain((1..=steps).map(|i| {
            let u = i as f64 / steps as f64;
            let g = (u * std::f64::consts::FRAC_PI_2).sin();
            (u * len, 20.0 * g.max(1e-3).log10() + m * (1.0 - u))
        }))
        .collect();
    let a_lanes = DeckLanes {
        gain_db: Lane::from(&a_gain),
        high_db: Lane::from(&[(0.0, 0.0), (len, -4.0)]),
        ..DeckLanes::unity()
    };
    let b_lanes = DeckLanes {
        gain_db: Lane::from(&b_gain),
        low_db: Lane::from(&[(0.0, -4.0), (len, 0.0)]),
        ..DeckLanes::unity()
    };
    Some(TransitionScript {
        recipe: Recipe::LongFade,
        a_start_s: a_start,
        a_map: plain_map(a_start),
        a_end_t: len,
        b_start_t: 0.0,
        b_entry_s: entry,
        end_t: len + 0.05,
        overlap: (0.0, len),
        a: a_lanes,
        b: b_lanes,
        echo: None,
        report: PlanReport {
            recipe: "long_fade".into(),
            exit_s: a_start,
            entry_s: entry,
            overlap_s: len,
            ..Default::default()
        },
    })
}

// ------------------------------------------------------------- prediction

/// Band centre frequencies for filter attenuation estimates.
const BAND_HZ: [f64; 5] = [40.0, 120.0, 450.0, 1400.0, 5000.0];

fn db_to_power(db: f64) -> f64 {
    if db <= KILL_DB {
        0.0
    } else {
        10f64.powf(db / 10.0)
    }
}

/// One deck at one instant: band powers after the lanes, and its unit.
fn deck_bands(map: &TrackMap, pos: f64, lanes: &DeckLanes, t: f64) -> Option<([f64; 5], usize)> {
    if pos < map.first_audible_s || pos > map.last_audible_s {
        return None;
    }
    let i = map.unit_at(pos);
    let u = &map.units[i];
    let g = db_to_power(lanes.gain_db.at(t));
    let (low, mid, high) = (
        db_to_power(lanes.low_db.at(t)),
        db_to_power(lanes.mid_db.at(t)),
        db_to_power(lanes.high_db.at(t)),
    );
    let (hp, lp) = (lanes.hp_hz.at_hz(t), lanes.lp_hz.at_hz(t));
    let mut out = [0f64; 5];
    for (k, slot) in out.iter_mut().enumerate() {
        let eq = match k {
            0 | 1 => low,
            2 | 3 => mid,
            _ => high,
        };
        let f = BAND_HZ[k];
        let lp_att = 1.0 / (1.0 + (f / lp).powi(4));
        let hp_att = 1.0 / (1.0 + (hp / f).powi(4));
        *slot = 10f64.powf(u.bands_db[k] as f64 / 10.0) * eq * g * lp_att * hp_att;
    }
    Some((out, i))
}

/// Mean vocal activity of `map` over `[from, to)` seconds of the track,
/// weighted by how much of each unit lies inside; 0 outside the track or
/// when its vocals are unknown.
fn vocal_over(map: &TrackMap, from: f64, to: f64) -> f64 {
    if !map.vocals || to <= from {
        return 0.0;
    }
    let (mut sum, mut len) = (0.0, 0.0);
    for u in &map.units[map.unit_at(from)..] {
        if u.t >= to {
            break;
        }
        let inside = (u.t + u.dur).min(to) - u.t.max(from);
        if inside > 0.0 {
            sum += u.vocal as f64 * inside;
            len += inside;
        }
    }
    if len > 0.0 {
        sum / (to - from).max(len)
    } else {
        0.0
    }
}

/// Seconds either side of a cut that say whether it falls inside a sung
/// line: singing just before it and just after it (in the track as written).
const LINE_S: f64 = 0.75;

/// How much a cut at `pos` on `map` falls inside a vocal line, 0..1: the
/// voice is heard just before and the line goes on after.
fn line_cut(map: &TrackMap, pos: f64) -> f64 {
    vocal_over(map, pos - LINE_S, pos) * vocal_over(map, pos, pos + LINE_S)
}

/// Loudness of a deck's bands relative to its unit loudness (the bands carry
/// the gains; the unit's own loudness anchors the absolute level).
fn deck_loudness(map: &TrackMap, unit: usize, bands: &[f64; 5]) -> f64 {
    let u = &map.units[unit];
    let raw: f64 = u
        .bands_db
        .iter()
        .map(|&d| 10f64.powf(d as f64 / 10.0))
        .sum();
    let now: f64 = bands.iter().sum();
    if now <= 0.0 || raw <= 0.0 {
        return -120.0;
    }
    u.loud_db as f64 + 10.0 * (now / raw).log10()
}

/// The level trim (loudness continuity, the scorecard's volume axis): most it
/// takes off, the excess it leaves, and its grid.
const TRIM_MAX_DB: f64 = 6.0;
const TRIM_TOLERANCE_DB: f64 = 0.5;
const TRIM_STEP_S: f64 = 0.5;
/// Half the window the trim (and the dip and bump terms) average over.
const LEVEL_HALF_WINDOW_S: f64 = 1.5;

/// The predicted mix level and the level it should hold, every `STEP_S`
/// over `[lo, hi]`: the dip and bump model of `predict`, without the echo.
fn level_track(inp: &PlanInput, s: &TransitionScript, lo: f64, hi: f64) -> Vec<(f64, f64, f64)> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    let bo = reference_out_db(a, sa, s.a_map.at(s.overlap.0));
    let bi = reference_in_db(b, sb, s.b_entry_s);
    let mut out = Vec::new();
    let mut t = lo;
    while t <= hi {
        let la = if t < s.a_end_t {
            deck_bands(a, s.a_map.at(t), &s.a, t)
                .map_or(-120.0, |(bands, i)| deck_loudness(a, i, &bands))
        } else {
            -120.0
        };
        let lb = if t >= s.b_start_t {
            deck_bands(b, s.b_entry_s + (t - s.b_start_t), &s.b, t)
                .map_or(-120.0, |(bands, i)| deck_loudness(b, i, &bands))
        } else {
            -120.0
        };
        let mix = 10.0
            * (10f64.powf(la / 10.0) + 10f64.powf(lb / 10.0))
                .max(1e-12)
                .log10();
        let frac = ((t - s.overlap.0) / (s.overlap.1 - s.overlap.0).max(1e-3)).clamp(0.0, 1.0);
        out.push((t, mix, bo + frac * (bi - bo)));
        t += STEP_S;
    }
    out
}

/// `base + extra`, both piecewise linear: exact on the union of their
/// breakpoints. A killed point stays killed.
fn add_lanes(base: &Lane, extra: &Lane) -> Lane {
    let mut ts: Vec<f64> = base
        .points
        .iter()
        .chain(&extra.points)
        .map(|p| p.0)
        .collect();
    ts.sort_by(|x, y| x.total_cmp(y));
    ts.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
    Lane {
        points: ts
            .into_iter()
            .map(|t| {
                let v = base.at(t);
                (
                    t,
                    if v <= KILL_DB {
                        v
                    } else {
                        (v + extra.at(t)).max(KILL_DB)
                    },
                )
            })
            .collect(),
    }
}

/// Takes a predicted bump out of an overlap: where the mix, averaged as the
/// bump term averages it, rises over the level the transition should hold,
/// both decks come down together (their balance stays as planned). Only
/// cuts, never boosts; zero outside the overlap, so the incoming track still
/// ends untouched. Phrase Blends measured +1.8 LU in the lab without it
/// (2026-12-13, 28 blends), against 0.4–0.7 LU for the other recipes.
fn trim_overlap_level(inp: &PlanInput, s: &mut TransitionScript) {
    let (o0, o1) = s.overlap;
    if o1 - o0 < 2.0 * TRIM_STEP_S {
        return;
    }
    let track = level_track(inp, s, o0 - LEVEL_HALF_WINDOW_S, o1 + LEVEL_HALF_WINDOW_S);
    let w = (LEVEL_HALF_WINDOW_S / STEP_S).round() as usize;
    let excess_at = |t: f64| -> f64 {
        let i = (((t - track[0].0) / STEP_S).round().max(0.0) as usize).min(track.len() - 1);
        let (lo_i, hi_i) = (i.saturating_sub(w), (i + w + 1).min(track.len()));
        let p: f64 = track[lo_i..hi_i]
            .iter()
            .map(|l| 10f64.powf(l.1 / 10.0))
            .sum::<f64>()
            / (hi_i - lo_i) as f64;
        (10.0 * p.max(1e-12).log10() - track[i].2 - TRIM_TOLERANCE_DB).clamp(0.0, TRIM_MAX_DB)
    };
    let n = ((o1 - o0) / TRIM_STEP_S).ceil() as usize;
    let mut points = vec![(o0, 0.0)];
    for k in 1..n {
        let t = o0 + k as f64 * TRIM_STEP_S;
        points.push((t, -excess_at(t)));
    }
    points.push((o1, 0.0));
    if points.iter().all(|p| p.1 > -0.1) {
        return;
    }
    let trim = Lane::from(&points);
    s.a.gain_db = add_lanes(&s.a.gain_db, &trim);
    s.b.gain_db = add_lanes(&s.b.gain_db, &trim);
}

/// The predicted scorecard terms of a script, from the maps.
fn predict(inp: &PlanInput, s: &TransitionScript) -> Vec<(&'static str, f64)> {
    let (a, b, sa, sb) = (inp.a, inp.b, inp.sa, inp.sb);
    let lo = s.overlap.0.min(s.b_start_t) - 3.0;
    let hi = s.overlap.1.max(s.a_end_t) + 3.0;
    let (bo, bi) = (
        reference_out_db(a, sa, s.a_map.at(s.overlap.0)),
        reference_in_db(b, sb, s.b_entry_s),
    );
    let floor = bo.min(bi) - 10.0;
    let mut loud: Vec<(f64, f64, f64)> = Vec::new(); // (t, mix, reference)
    let (mut hole, mut clash, mut vocal, mut rough_sum, mut rough_n) = (0.0, 0.0, 0.0, 0.0, 0usize);
    // Two steady beats overlapping without being matched flam and clutter
    // (the scorecard's meter terms); only a Phrase Blend aligns them.
    let aligned = s.recipe == Recipe::PhraseBlend;
    let mut rhythm = 0.0;
    let echo_decay = s.echo.as_ref().map(|e| (e.delay_s, e.feedback));
    // When the outgoing track stops being heard (15 dB under its reference,
    // or its deck's end), for the cut-line term.
    let mut a_gone_t: Option<f64> = None;
    let mut t = lo;
    while t <= hi {
        let a_pos = s.a_map.at(t);
        let mut a_now = if t < s.a_end_t {
            deck_bands(a, a_pos, &s.a, t)
        } else {
            None
        };
        // An echo rings on after the cut: repeats fall by the feedback.
        if a_now.is_none() && t >= s.a_end_t {
            if let Some((delay, fb)) = echo_decay {
                let n = ((t - s.a_end_t) / delay).floor() + 1.0;
                let g = fb.powf(n);
                if g > 0.01 {
                    let pos = s.a_map.at(s.a_end_t - 0.05);
                    if let Some((mut bands, i)) = deck_bands(a, pos, &DeckLanes::unity(), t) {
                        for (k, v) in bands.iter_mut().enumerate() {
                            *v *= g * g * if k < 2 { 0.1 } else { 1.0 };
                        }
                        a_now = Some((bands, i));
                    }
                }
            }
        }
        let b_now = if t >= s.b_start_t {
            let pos = s.b_entry_s + (t - s.b_start_t);
            deck_bands(b, pos, &s.b, t)
        } else {
            None
        };
        let la = a_now
            .as_ref()
            .map_or(-120.0, |(bands, i)| deck_loudness(a, *i, bands));
        let lb = b_now
            .as_ref()
            .map_or(-120.0, |(bands, i)| deck_loudness(b, *i, bands));
        if a_gone_t.is_none() && t >= s.overlap.0 && t < s.a_end_t && la < bo - 15.0 {
            a_gone_t = Some(t);
        }
        let mix = 10.0
            * (10f64.powf(la / 10.0) + 10f64.powf(lb / 10.0))
                .max(1e-12)
                .log10();
        let frac = ((t - s.overlap.0) / (s.overlap.1 - s.overlap.0).max(1e-3)).clamp(0.0, 1.0);
        loud.push((t, mix, bo + frac * (bi - bo)));
        if mix < floor && t > s.overlap.0 - 0.5 && t < s.overlap.1 + 0.5 {
            hole += STEP_S;
        }
        if let (Some((ba, ia)), Some((bb, ib))) = (&a_now, &b_now) {
            if !aligned && (la - lb).abs() <= 12.0 {
                let (ua, ub) = (&a.units[*ia], &b.units[*ib]);
                if ua.real && ua.conf >= STEADY_CONF && ub.real && ub.conf >= STEADY_CONF {
                    // How much of each kick and hat band is still heard.
                    let kept = |bands: &[f64; 5], db: &[f32; 5]| -> f64 {
                        let raw: f64 = [0, 1, 4]
                            .iter()
                            .map(|&k| 10f64.powf(db[k] as f64 / 10.0))
                            .sum();
                        let now = bands[0] + bands[1] + bands[4];
                        if raw > 0.0 {
                            (now / raw).min(1.0)
                        } else {
                            0.0
                        }
                    };
                    rhythm += STEP_S * kept(ba, &ua.bands_db).min(kept(bb, &ub.bands_db));
                }
            }
            let low_a = ba[0] + ba[1];
            let low_b = bb[0] + bb[1];
            if low_a > 0.0 && low_b > 0.0 {
                let gap = 10.0 * (low_a.max(low_b) / low_a.min(low_b)).log10();
                let typical = 10f64.powf((bo.max(bi) - 12.0) / 10.0);
                if gap <= 6.0 && low_a.min(low_b) > typical * 0.1 {
                    clash += STEP_S;
                }
            }
            let mid_a: f64 = ba[2] + ba[3];
            let mid_b: f64 = bb[2] + bb[3];
            let mids_together = mid_a > 0.0
                && mid_b > 0.0
                && 10.0 * (mid_a.max(mid_b) / mid_a.min(mid_b)).log10() <= 12.0;
            if mids_together {
                let (ua, ub) = (&a.units[*ia], &b.units[*ib]);
                if ua.vocal > 0.5 && ub.vocal > 0.5 {
                    vocal += STEP_S;
                }
                let pa: Vec<(f32, f32)> = ua.peaks.iter().map(|p| (p[0], p[1])).collect();
                let pb: Vec<(f32, f32)> = ub.peaks.iter().map(|p| (p[0], p[1])).collect();
                rough_sum +=
                    dissonance_sets(&pa, &pb) - 0.5 * (own_dissonance(&pa) + own_dissonance(&pb));
                rough_n += 1;
            }
        }
        t += STEP_S;
    }
    // Short-term (3 s) averages for the dip and bump.
    let w = (1.5 / STEP_S) as usize;
    let (mut dip, mut bump) = (0.0f64, 0.0f64);
    for i in 0..loud.len() {
        let lo_i = i.saturating_sub(w);
        let hi_i = (i + w + 1).min(loud.len());
        let p: f64 = loud[lo_i..hi_i]
            .iter()
            .map(|l| 10f64.powf(l.1 / 10.0))
            .sum::<f64>()
            / (hi_i - lo_i) as f64;
        let st = 10.0 * p.max(1e-12).log10();
        dip = dip.max(loud[i].2 - st);
        bump = bump.max(st - loud[i].2);
    }
    let rough = if rough_n > 0 {
        rough_sum / rough_n as f64
    } else {
        0.0
    };
    // Content: outgoing body dropped after its exit, incoming body skipped.
    let a_last_heard = s.a_map.at(s.a_end_t);
    let cut_out = (sa.ending.body_end_s - a_last_heard).max(0.0);
    let cut_in = (s.b_entry_s - sb.opening.entry_s).max(0.0);
    let beat_risk = match s.recipe {
        Recipe::PhraseBlend => {
            let x = s.report.exit_s;
            let y = s.report.entry_s;
            1.0 - steady_share(a, x, x + s.report.overlap_s).min(steady_share(
                b,
                y,
                y + s.report.overlap_s,
            ))
        }
        Recipe::CutOnTheOne => 0.5 * (1.0 - steady_share(b, s.b_entry_s, s.b_entry_s + 4.0)),
        _ => 0.0,
    };
    // Cue quality: exits and entries on strong boundaries. The incoming
    // track's natural start (its first audible moment or first steady
    // downbeat) is a perfect entry.
    let natural_entry = (s.b_entry_s - sb.opening.first_audible_s).abs() < 0.5
        || sb
            .opening
            .first_downbeat
            .is_some_and(|i| (b.units[i].t - s.b_entry_s).abs() < 0.03);
    let cue = match s.recipe {
        Recipe::PhraseBlend | Recipe::CutOnTheOne | Recipe::EchoOut => {
            let entry_strength = if natural_entry {
                1.0
            } else {
                strength_at(sb, s.report.entry_s)
            };
            (1.0 - strength_at(sa, s.report.exit_s)) + 0.5 * (1.0 - entry_strength)
        }
        _ => 0.0,
    };
    let variety = match inp.recent.iter().position(|&r| r == s.recipe) {
        Some(0) => 1.0,
        Some(_) => 0.4,
        None => 0.0,
    };
    // Abruptness: how different the last of the outgoing track heard is from
    // the first of the incoming, softened by the overlap that spreads it.
    let a_heard_end = s.a_map.at(s.a_end_t);
    let contrast = timbre_contrast(
        a,
        a_heard_end - 2.0,
        a_heard_end,
        b,
        s.b_entry_s,
        s.b_entry_s + 2.0,
    );
    let spread = (s.overlap.1 - s.overlap.0).max(0.0);
    let abrupt = contrast / (1.0 + spread / 4.0);
    // A singer cut off mid-line (AM2-D5): where the outgoing track stops
    // being heard, and where the incoming one starts. An echo carries the
    // last words on, the DJ's way out of a line, so it counts half.
    let a_gone = s.a_map.at(a_gone_t.unwrap_or(s.a_end_t).min(s.a_end_t));
    let out_line = line_cut(a, a_gone) * if s.echo.is_some() { 0.5 } else { 1.0 };
    let in_line = line_cut(b, s.b_entry_s);
    vec![
        ("dip", dip.clamp(0.0, 20.0)),
        ("bump", bump.clamp(0.0, 20.0)),
        ("hole", hole),
        ("low_clash", clash),
        ("rhythm", rhythm),
        ("vocal", vocal),
        ("vocal_cut", out_line + in_line),
        ("rough", rough.max(0.0)),
        ("beat_risk", beat_risk),
        ("glide", s.a_map.discomfort_s()),
        ("cut", cut_out + cut_in),
        ("cue", cue),
        ("variety", variety),
        ("abrupt", abrupt),
        ("prior", prior(inp, s)),
    ]
}

/// The level a transition should hold at its start: the outgoing track's own
/// level over the 4 s before its exit (an outro may be quieter than the body,
/// and that is the music, not the transition), but never more than 6 dB under
/// its body (an exit deep inside a fade-out is the "too faint" fault).
pub fn reference_out_db(a: &TrackMap, sa: &Structure, exit_pos: f64) -> f64 {
    let mut v: Vec<f32> = (0..40)
        .map(|k| a.loudness_at(exit_pos - 4.0 + k as f64 * 0.1))
        .collect();
    v.sort_by(|x, y| x.total_cmp(y));
    let local = v[v.len() / 2] as f64;
    local.max(sa.body_end_db as f64 - 6.0)
}

/// The level a transition should reach on the incoming side: the incoming
/// track's level from its entry on (`structure::level_from_db`). Entering at
/// the start that is its body's start level; an entry deeper in (an intro
/// skipped, a chorus) joins the music there. Measured from the opening
/// instead, an entry on a loud riff after a quiet intro read as a 14 LU bump
/// (session 1b, 2026-12-13).
pub fn reference_in_db(b: &TrackMap, sb: &Structure, entry_s: f64) -> f64 {
    if entry_s <= b.first_audible_s + 0.5 {
        sb.body_start_db as f64
    } else {
        level_from_db(b, entry_s) as f64
    }
}

/// Timbre distance between two regions: MFCC distance (scaled) plus chroma
/// cosine distance. About 0 for the same material, ~1–2 for different songs.
fn timbre_contrast(a: &TrackMap, a0: f64, a1: f64, b: &TrackMap, b0: f64, b1: f64) -> f64 {
    let mean = |m: &TrackMap, from: f64, to: f64| -> Option<([f64; 13], [f64; 12])> {
        let units: Vec<_> = m.units.iter().filter(|u| u.t >= from && u.t < to).collect();
        if units.is_empty() {
            return None;
        }
        let n = units.len() as f64;
        let mut mf = [0f64; 13];
        let mut ch = [0f64; 12];
        for u in units {
            for (i, v) in u.mfcc.iter().enumerate() {
                mf[i] += *v as f64 / n;
            }
            for (i, v) in u.chroma.iter().enumerate() {
                ch[i] += *v as f64 / n;
            }
        }
        Some((mf, ch))
    };
    let (Some((ma, ca)), Some((mb, cb))) = (mean(a, a0, a1), mean(b, b0, b1)) else {
        return 0.5;
    };
    let mfcc = ma
        .iter()
        .zip(&mb)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
        / 30.0;
    let dot: f64 = ca.iter().zip(&cb).map(|(x, y)| x * y).sum();
    let na = ca.iter().map(|x| x * x).sum::<f64>().sqrt();
    let nb = cb.iter().map(|x| x * x).sum::<f64>().sqrt();
    let chroma = if na > 1e-9 && nb > 1e-9 {
        1.0 - dot / (na * nb)
    } else {
        0.5
    };
    mfcc + chroma
}

/// The owner's target as a prior (owner, 2026-12-12: "Adaptive DJ" — long
/// blends when a pair fits, a short musical hand-off on a downbeat when it
/// doesn't; Subtle keeps the songs): a small cost per recipe, and more for a
/// fade that crosses two steady beats, the "just a fade" the owner found in
/// AutoMix (2026-12-13: such fades won 21 of 46 corpus pairs at Balanced).
fn prior(inp: &PlanInput, s: &TransitionScript) -> f64 {
    let base = recipe_prior(inp.intensity, s.recipe);
    if !matches!(s.recipe, Recipe::LongFade | Recipe::FilterHandoff) {
        return base;
    }
    let extra = match inp.intensity {
        Intensity::Subtle => return base,
        Intensity::Balanced => FADE_OVER_BEATS_BALANCED,
        Intensity::Bold => FADE_OVER_BEATS_BOLD,
    };
    if fade_crosses_beats(inp, s) {
        base + extra
    } else {
        base
    }
}

/// Extra prior for a fade over two steady beats.
const FADE_OVER_BEATS_BALANCED: f64 = 0.3;
const FADE_OVER_BEATS_BOLD: f64 = 0.4;
/// The span of each track a fade is judged on, at least.
const FADE_JUDGE_S: f64 = 4.0;

/// Whether both tracks keep a steady beat where a fade overlaps them.
fn fade_crosses_beats(inp: &PlanInput, s: &TransitionScript) -> bool {
    let len = (s.overlap.1 - s.overlap.0).max(FADE_JUDGE_S);
    let xa = s.a_map.at(s.overlap.0);
    let yb = s.b_entry_s + (s.overlap.0 - s.b_start_t).max(0.0);
    steady_share(inp.a, xa, xa + len) >= MIN_REGION_STEADY
        && steady_share(inp.b, yb, yb + len) >= MIN_REGION_STEADY
}

fn recipe_prior(intensity: Intensity, recipe: Recipe) -> f64 {
    use Recipe::*;
    match intensity {
        Intensity::Subtle => match recipe {
            PhraseBlend => 0.15,
            CutOnTheOne => 0.25,
            EchoOut => 0.3,
            FilterHandoff => 0.1,
            BeatSegue | LongFade => 0.0,
        },
        Intensity::Balanced => match recipe {
            PhraseBlend => 0.0,
            CutOnTheOne => 0.2,
            EchoOut => 0.25,
            FilterHandoff => 0.15,
            BeatSegue => 0.2,
            LongFade => 0.1,
        },
        Intensity::Bold => match recipe {
            PhraseBlend => 0.0,
            CutOnTheOne => 0.15,
            EchoOut => 0.2,
            FilterHandoff => 0.15,
            BeatSegue => 0.3,
            LongFade => 0.2,
        },
    }
}

/// Weight and "clearly bad" level per predicted term.
fn term_weight(name: &str) -> (f64, f64) {
    match name {
        "dip" => (1.0, 6.0),
        "bump" => (0.8, 4.0),
        "hole" => (1.0, 1.0),
        "low_clash" => (0.8, 4.0),
        "rhythm" => (0.8, 4.0),
        "vocal" => (1.0, 2.0),
        "vocal_cut" => (0.8, 1.0),
        "rough" => (0.6, 0.15),
        "beat_risk" => (1.2, 0.4),
        "glide" => (0.4, 4.0),
        "cut" => (0.5, 20.0),
        "cue" => (0.6, 1.0),
        "variety" => (0.3, 1.0),
        "abrupt" => (0.8, 1.0),
        "prior" => (1.0, 1.0),
        _ => (0.0, 1.0),
    }
}

fn cost_of(terms: &[(&'static str, f64)]) -> f64 {
    terms
        .iter()
        .map(|(n, v)| {
            let (w, bad) = term_weight(n);
            w * (v / bad).min(2.0)
        })
        .sum()
}

// --------------------------------------------------------------- planning

/// Every candidate the intensity allows, best first.
pub fn candidates(inp: &PlanInput) -> Vec<Candidate> {
    let (sa, sb) = (inp.sa, inp.sb);
    let lim = inp.intensity.limits();
    // Exit window on the outgoing track: from its body's end minus the cut
    // budget (and the longest overlap) to its last audible bar.
    let body_end = sa.ending.body_end_s;
    let win_lo = (body_end - lim.cut_budget_s - lim.max_overlap_s).max(inp.a_earliest_s);
    let win_hi = sa.ending.last_audible_s - 0.5;
    let exits: Vec<usize> = sa
        .bars
        .iter()
        .enumerate()
        .filter(|(_, bar)| bar.t >= win_lo && bar.t <= win_hi)
        .map(|(i, _)| i)
        .collect();
    // Entries: the first steady downbeat and the strongest bars within the
    // skip budget.
    let entry_lo = sb.opening.first_audible_s;
    let skip_limit = sb
        .bars
        .iter()
        .filter(|bar| bar.t >= entry_lo)
        .nth(lim.skip_bars)
        .map_or(inp.b_latest_entry_s, |bar| bar.t.min(inp.b_latest_entry_s));
    let entries: Vec<usize> = sb
        .bars
        .iter()
        .enumerate()
        .filter(|(i, bar)| {
            bar.t >= entry_lo - 0.05
                && bar.t <= skip_limit
                && (Some(bar.unit) == sb.opening.first_downbeat || bar.strength >= 0.45 || *i == 0)
        })
        .map(|(i, _)| i)
        .collect();
    let natural_entry = sb.opening.first_audible_s;
    let mut scripts: Vec<TransitionScript> = Vec::new();
    for &ka in &exits {
        for &kb in &entries {
            for &n in BLEND_LENGTHS.iter().filter(|&&n| n <= lim.max_bars) {
                for relation in [Relation::Same, Relation::OutDouble, Relation::OutHalf] {
                    if let Some(s) = phrase_blend(inp, ka, kb, n, relation) {
                        scripts.push(s);
                    }
                }
            }
            if let Some(s) = cut_on_the_one(inp, ka, kb) {
                scripts.push(s);
            }
        }
        if lim.echo {
            for bars_after in [0, 1] {
                if let Some(s) = echo_out(inp, ka, natural_entry, bars_after) {
                    scripts.push(s);
                }
            }
        }
    }
    // Fades and hand-offs around the outgoing body's end; the short ones for
    // pairs whose rhythms would clash over a long overlap.
    for len in [3.0, 4.5, 6.0, 9.0, 12.0, 16.0, 20.0]
        .into_iter()
        .filter(|&l| l <= lim.max_overlap_s)
    {
        for frac in [0.75, 0.5, 0.25] {
            let x = body_end - len * frac;
            if x < inp.a_earliest_s || x > sa.ending.last_audible_s {
                continue;
            }
            if let Some(s) = long_fade(inp, x, len, natural_entry) {
                scripts.push(s);
            }
            if lim.echo {
                if let Some(s) = filter_handoff(inp, x, len.min(12.0), natural_entry) {
                    scripts.push(s);
                }
            }
        }
    }
    if let Some(s) = beat_segue(inp, natural_entry) {
        scripts.push(s);
    }
    let total = scripts.len();
    let mut out: Vec<Candidate> = scripts
        .into_iter()
        .map(|mut script| {
            if matches!(
                script.recipe,
                Recipe::PhraseBlend | Recipe::LongFade | Recipe::FilterHandoff
            ) {
                trim_overlap_level(inp, &mut script);
            }
            let terms = predict(inp, &script);
            let cost = cost_of(&terms);
            script.report.cost = cost;
            script.report.terms = terms.iter().map(|(n, v)| (n.to_string(), *v)).collect();
            script.report.candidates = total;
            Candidate { script, cost }
        })
        .collect();
    out.sort_by(|x, y| x.cost.total_cmp(&y.cost));
    out
}

/// The best candidate, or `None` when nothing fits (AutoMix plans it).
pub fn plan(inp: &PlanInput) -> Option<TransitionScript> {
    candidates(inp).into_iter().next().map(|c| c.script)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automix2::structure::{analyse, tests::synthetic_map};

    #[test]
    fn a_cut_inside_a_sung_line_is_seen() {
        let mut m = synthetic_map(60.0, 120.0, 8, |_| -10.0);
        // Sung from 10 s to 20 s.
        for u in &mut m.units {
            u.vocal = if (10.0..20.0).contains(&u.t) {
                1.0
            } else {
                0.0
            };
        }
        assert!(line_cut(&m, 15.0) > 0.9, "mid-line");
        assert!(line_cut(&m, 20.0) < 0.05, "the line just ended");
        assert!(line_cut(&m, 10.0) < 0.05, "before it starts");
        // Unknown vocals cost nothing.
        m.vocals = false;
        assert_eq!(line_cut(&m, 15.0), 0.0);
    }

    fn input<'a>(
        a: &'a TrackMap,
        sa: &'a Structure,
        b: &'a TrackMap,
        sb: &'a Structure,
        recent: &'a [Recipe],
    ) -> PlanInput<'a> {
        PlanInput {
            a,
            sa,
            b,
            sb,
            intensity: Intensity::Balanced,
            a_earliest_s: 0.0,
            b_latest_entry_s: 120.0,
            recent,
        }
    }

    /// A different song: its own timbre and harmony.
    fn other_song(mut m: TrackMap) -> TrackMap {
        for u in &mut m.units {
            u.mfcc[1] += 12.0;
            u.mfcc[3] -= 8.0;
            u.chroma.rotate_right(5);
        }
        m
    }

    /// A dance-style track: 104 bars at `bpm` from 0.5 s, sections every 8
    /// bars, the last 16 bars an outro 4 dB down, ending on the bar line.
    fn track_with_outro(bpm: f64) -> TrackMap {
        let bar = 4.0 * 60.0 / bpm;
        let outro_from = 0.5 + 88.0 * bar;
        let end = 0.5 + 104.0 * bar;
        let mut m = synthetic_map(end + 0.5, bpm, 8, move |t| {
            if t < outro_from {
                -10.0
            } else {
                -14.0
            }
        });
        m.last_audible_s = end;
        m
    }

    fn describe(cands: &[Candidate]) -> String {
        [
            Recipe::PhraseBlend,
            Recipe::LongFade,
            Recipe::BeatSegue,
            Recipe::CutOnTheOne,
            Recipe::FilterHandoff,
            Recipe::EchoOut,
        ]
        .iter()
        .filter_map(|&r| cands.iter().find(|c| c.script.recipe == r))
        .map(|c| {
            let terms: Vec<String> = c
                .script
                .report
                .terms
                .iter()
                .filter(|t| t.1.abs() > 1e-3)
                .map(|(n, v)| format!("{n}={v:.2}"))
                .collect();
            format!("{:?} {:.3}: {}", c.script.recipe, c.cost, terms.join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    #[test]
    fn steady_pairs_at_close_tempos_get_a_beat_matched_phrase_blend() {
        let a = track_with_outro(124.0);
        let b = other_song(synthetic_map(200.0, 126.0, 8, |_| -11.0));
        let (sa, sb) = (analyse(&a), analyse(&b));
        let cands = candidates(&input(&a, &sa, &b, &sb, &[]));
        let summary = describe(&cands);
        let s = cands.into_iter().next().expect("a plan").script;
        assert_eq!(s.recipe, Recipe::PhraseBlend, "{summary}");
        // The exit and the entry are bar starts on the phrase grid.
        assert!(bar_index_at(&sa, s.report.exit_s).is_some());
        assert!(s.report.glide_pct.abs() > 0.5 && s.report.glide_pct.abs() < 6.0);
        // During the overlap the outgoing beats land on the incoming beats.
        let b_beats = beats_in(&b, s.b_entry_s, s.b_entry_s + s.report.overlap_s);
        for bb in b_beats.iter().take(8) {
            let t = s.b_start_t + (bb - s.b_entry_s);
            let pos = s.a_map.at(t);
            let nearest = a
                .units
                .iter()
                .map(|u| (u.t - pos).abs())
                .fold(f64::INFINITY, f64::min);
            assert!(nearest < 0.002, "{nearest}");
        }
    }

    #[test]
    fn tempos_far_apart_never_beat_match() {
        let a = synthetic_map(200.0, 90.0, 8, |_| -10.0);
        let b = synthetic_map(200.0, 140.0, 8, |_| -10.0);
        let (sa, sb) = (analyse(&a), analyse(&b));
        let cands = candidates(&input(&a, &sa, &b, &sb, &[]));
        assert!(!cands.is_empty());
        assert!(cands.iter().all(|c| c.script.recipe != Recipe::PhraseBlend));
    }

    fn prior_term(c: &Candidate) -> f64 {
        c.script
            .report
            .terms
            .iter()
            .find(|(n, _)| n == "prior")
            .map(|t| t.1)
            .unwrap()
    }

    /// The prior of the fade that starts deepest inside the outgoing body
    /// (the cheapest fades may start after its last beat).
    fn inner_fade_prior(cands: &[Candidate]) -> f64 {
        let fade = cands
            .iter()
            .filter(|c| c.script.recipe == Recipe::LongFade)
            .min_by(|x, y| x.script.a_start_s.total_cmp(&y.script.a_start_s))
            .expect("a fade");
        prior_term(fade)
    }

    #[test]
    fn a_fade_over_two_steady_beats_costs_more_unless_subtle() {
        let a = synthetic_map(200.0, 90.0, 8, |_| -10.0);
        let b = other_song(synthetic_map(200.0, 140.0, 8, |_| -10.0));
        let (sa, sb) = (analyse(&a), analyse(&b));
        let mut inp = input(&a, &sa, &b, &sb, &[]);
        let balanced = candidates(&inp);
        let fade = inner_fade_prior(&balanced);
        assert!(
            (fade - (0.1 + FADE_OVER_BEATS_BALANCED)).abs() < 1e-9,
            "{fade}"
        );
        // The beat-aware hand-offs keep their own prior.
        let cut = balanced
            .iter()
            .find(|c| c.script.recipe == Recipe::CutOnTheOne)
            .expect("a cut");
        assert!((prior_term(cut) - 0.2).abs() < 1e-9);
        inp.intensity = Intensity::Subtle;
        assert_eq!(inner_fade_prior(&candidates(&inp)), 0.0);

        // A beatless incoming track: a fade is the natural way in.
        let mut ambient = other_song(synthetic_map(200.0, 140.0, 8, |_| -10.0));
        for u in &mut ambient.units {
            u.real = false;
            u.conf = 0.1;
        }
        let s_amb = analyse(&ambient);
        let cands = candidates(&input(&a, &sa, &ambient, &s_amb, &[]));
        assert!((inner_fade_prior(&cands) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn the_incoming_reference_follows_the_entry() {
        // A minute of quiet intro, then the band comes in 16 dB louder.
        let b = synthetic_map(240.0, 120.0, 8, |t| if t < 62.0 { -24.0 } else { -8.0 });
        let sb = analyse(&b);
        // From the start: the opening's level, as before.
        assert_eq!(reference_in_db(&b, &sb, 0.0), sb.body_start_db as f64);
        assert!(
            (sb.body_start_db + 24.0).abs() < 0.5,
            "{}",
            sb.body_start_db
        );
        // Entering on the band: its level, not the intro's.
        let late = reference_in_db(&b, &sb, 64.0);
        assert!((late + 8.0).abs() < 0.5, "{late}");
    }

    fn term(s: &TransitionScript, name: &str) -> f64 {
        s.report
            .terms
            .iter()
            .find(|(n, _)| n == name)
            .map_or(0.0, |t| t.1)
    }

    #[test]
    fn the_level_trim_takes_the_bump_out_of_a_blend_and_leaves_the_end_untouched() {
        // Equally loud bodies: both full at the swap is where blends bump.
        let a = synthetic_map(200.0, 124.0, 8, |_| -10.0);
        let b = other_song(synthetic_map(200.0, 126.0, 8, |_| -10.0));
        let (sa, sb) = (analyse(&a), analyse(&b));
        let inp = input(&a, &sa, &b, &sb, &[]);
        let blend = candidates(&inp)
            .into_iter()
            .find(|c| c.script.recipe == Recipe::PhraseBlend)
            .expect("a blend")
            .script;
        assert_eq!(blend.report.why, "1:1");
        // The same script as the recipe builds it, then 4 dB too much of the
        // incoming deck through the middle of the overlap.
        let (ka, kb) = (
            bar_index_at(&sa, blend.report.exit_s).unwrap(),
            bar_index_at(&sb, blend.report.entry_s).unwrap(),
        );
        let mut raw = phrase_blend(&inp, ka, kb, blend.report.bars.unwrap(), Relation::Same)
            .expect("the blend again");
        let (o0, o1) = raw.overlap;
        let len = o1 - o0;
        raw.b.gain_db = add_lanes(
            &raw.b.gain_db,
            &Lane::from(&[
                (o0, 0.0),
                (o0 + 0.3 * len, 4.0),
                (o1 - 0.3 * len, 4.0),
                (o1, 0.0),
            ]),
        );
        let bump_of =
            |s: &TransitionScript| predict(&inp, s).iter().find(|t| t.0 == "bump").unwrap().1;
        let mut trimmed = raw.clone();
        trim_overlap_level(&inp, &mut trimmed);
        let (before, after) = (bump_of(&raw), bump_of(&trimmed));
        assert!(before > 2.0, "the bumped blend: {before}");
        assert!(after < before - 1.5, "trimmed {after} vs {before}");
        // Both decks come down together, only inside the overlap, never up.
        let mut t = o0 - 2.0;
        while t < trimmed.end_t + 2.0 {
            let da = trimmed.a.gain_db.at(t) - raw.a.gain_db.at(t);
            let db = trimmed.b.gain_db.at(t) - raw.b.gain_db.at(t);
            assert!(da <= 1e-9 && db <= 1e-9, "no boost at {t}: {da} {db}");
            if t < o0 || t > o1 {
                assert!(da.abs() < 1e-9 && db.abs() < 1e-9, "untouched at {t}");
            } else if raw.a.gain_db.at(t) > KILL_DB && raw.b.gain_db.at(t) > KILL_DB {
                assert!((da - db).abs() < 1e-6, "balance kept at {t}: {da} {db}");
            }
            t += 0.05;
        }
        assert_eq!(trimmed.b.gain_db.at(trimmed.end_t), 0.0);
        // The planner's own blend went through the trim: no bump left.
        assert!(term(&blend, "bump") <= 1.0, "{}", term(&blend, "bump"));
    }

    #[test]
    fn variety_moves_the_pick_off_a_repeated_recipe_on_a_near_tie() {
        let a = synthetic_map(200.0, 124.0, 8, |_| -10.0);
        let b = synthetic_map(200.0, 126.0, 8, |_| -11.0);
        let (sa, sb) = (analyse(&a), analyse(&b));
        let first = plan(&input(&a, &sa, &b, &sb, &[])).unwrap();
        let recent = [first.recipe];
        let cands = candidates(&input(&a, &sa, &b, &sb, &recent));
        let repeated = cands
            .iter()
            .find(|c| c.script.recipe == first.recipe)
            .unwrap();
        // The repeat now carries the variety penalty.
        assert!(repeated
            .script
            .report
            .terms
            .iter()
            .any(|(n, v)| n == "variety" && *v > 0.9));
    }

    #[test]
    fn every_candidate_respects_the_hold_back_limit() {
        let a = synthetic_map(200.0, 124.0, 8, |_| -10.0);
        let b = synthetic_map(200.0, 126.0, 8, |_| -11.0);
        let (sa, sb) = (analyse(&a), analyse(&b));
        let mut inp = input(&a, &sa, &b, &sb, &[]);
        inp.a_earliest_s = 170.0;
        for c in candidates(&inp) {
            assert!(
                c.script.a_start_s >= 170.0 - 1e-6,
                "{:?} starts at {}",
                c.script.recipe,
                c.script.a_start_s
            );
        }
    }
}
