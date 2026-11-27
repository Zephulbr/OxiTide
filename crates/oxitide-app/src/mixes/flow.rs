//! The flow order (V2-D15): a mix's tracks arranged so each one's end leads into the
//! next one's start. Pure functions over [`MixFeatures`].
//!
//! # The transition cost
//!
//! From track `a`'s end to track `b`'s start, three terms in one unit (1 is "a
//! noticeable step"):
//!
//! - **tempo**: the octave-folded tempo distance ([`folded_octaves`]) divided by
//!   [`TEMPO_STEP_OCTAVES`] (0.1 octave, about 7 %), times [`W_TEMPO_STEP`]; skipped when
//!   either side has no tempo;
//! - **level**: the difference between `a`'s end body and `b`'s start body in dB divided
//!   by [`LEVEL_STEP_DB`], times [`W_LEVEL_STEP`]; skipped when either side has no
//!   summary. The levels are the stored, **un-gained** ones: ReplayGain is off by
//!   default, it is a playback setting (the order of a mix must not change when it is
//!   switched), and the index's gains are tags that many files lack, so adding them
//!   would compare gained with un-gained tracks;
//! - **the ends**: [`KIND_COST`], a table of `a`'s ending against `b`'s opening.
//!
//! # The order
//!
//! Greedy nearest neighbour from the start, then 2-opt passes (reversing a run of the
//! path, with the asymmetric costs of the reversed run counted) until a pass finds no
//! gain or [`MAX_PASSES`] passes ran. Ties go to the earlier track in the input, and
//! nothing is random, so the same input gives the same order. A mix holds at most 100
//! tracks: the cost table is 100 × 100 and a pass 5,000 moves of constant cost.

use super::features::{folded_octaves, Closing, MixFeatures, Opening};
use oxitide_audio::automix::EndingKind;

/// A tempo step of this many octaves costs 1 (about 7 %: 120 into 128 BPM).
pub const TEMPO_STEP_OCTAVES: f64 = 0.1;
/// A level step of this many dB costs 1.
pub const LEVEL_STEP_DB: f64 = 6.0;
pub const W_TEMPO_STEP: f64 = 1.0;
pub const W_LEVEL_STEP: f64 = 1.0;
/// A fade-out at least this long (`decline_s`) is a long fade.
pub const LONG_FADE_S: f64 = 8.0;
/// An intro (leading silence included) at least this long is a long quiet intro.
pub const LONG_INTRO_S: f64 = 8.0;
/// The ends' cost when either side has no summary.
pub const UNKNOWN_ENDS_COST: f64 = 0.25;
/// The most 2-opt passes one order runs.
pub const MAX_PASSES: usize = 50;
/// A move must gain more than this to count, so rounding never loops.
const MIN_GAIN: f64 = 1e-9;

/// How a track ends, for [`KIND_COST`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndClass {
    HardStop,
    RingOut,
    Fade,
    LongFade,
    Sparse,
}

/// How a track opens, for [`KIND_COST`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenClass {
    /// At full level from the first sound.
    Cold,
    Plain,
    /// [`LONG_INTRO_S`] or more of intro and leading silence.
    LongIntro,
}

/// The ends' cost: rows are the outgoing [`EndClass`] (hard stop, ring-out, fade, long
/// fade, sparse), columns the incoming [`OpenClass`] (cold, plain, long intro).
///
/// A hard stop into a cold open is a clean cut (0); a long fade into a long quiet intro
/// leaves a lull of quiet music on both sides (1.5, the worst); a fade into a cold open
/// jumps from quiet to full (0.5, 0.75 after a long fade).
pub const KIND_COST: [[f64; 3]; 5] = [
    // cold, plain, long intro
    [0.0, 0.25, 0.75], // hard stop
    [0.25, 0.0, 0.25], // ring-out
    [0.5, 0.0, 0.5],   // fade
    [0.75, 0.25, 1.5], // long fade
    [0.5, 0.0, 0.5],   // sparse
];

pub fn end_class(closing: &Closing) -> EndClass {
    match closing.ending {
        EndingKind::HardStop => EndClass::HardStop,
        EndingKind::RingOut => EndClass::RingOut,
        EndingKind::FadeOut if closing.decline_s >= LONG_FADE_S => EndClass::LongFade,
        EndingKind::FadeOut => EndClass::Fade,
        EndingKind::Sparse => EndClass::Sparse,
    }
}

pub fn open_class(opening: &Opening) -> OpenClass {
    if opening.cold_open {
        OpenClass::Cold
    } else if opening.intro_s + opening.lead_silence_s >= LONG_INTRO_S {
        OpenClass::LongIntro
    } else {
        OpenClass::Plain
    }
}

fn ends_cost(closing: Option<&Closing>, opening: Option<&Opening>) -> f64 {
    match (closing, opening) {
        (Some(closing), Some(opening)) => {
            let row = match end_class(closing) {
                EndClass::HardStop => 0,
                EndClass::RingOut => 1,
                EndClass::Fade => 2,
                EndClass::LongFade => 3,
                EndClass::Sparse => 4,
            };
            let column = match open_class(opening) {
                OpenClass::Cold => 0,
                OpenClass::Plain => 1,
                OpenClass::LongIntro => 2,
            };
            KIND_COST[row][column]
        }
        _ => UNKNOWN_ENDS_COST,
    }
}

/// The cost of playing `b` after `a` (see the module doc). Never negative; not symmetric.
pub fn transition_cost(a: &MixFeatures, b: &MixFeatures) -> f64 {
    let mut cost = ends_cost(a.closing.as_ref(), b.opening.as_ref());
    if let (Some(x), Some(y)) = (a.tempo, b.tempo) {
        cost += W_TEMPO_STEP * folded_octaves(x, y) / TEMPO_STEP_OCTAVES;
    }
    if let (Some(end), Some(start)) = (&a.closing, &b.opening) {
        cost += W_LEVEL_STEP * (end.body_db - start.body_db).abs() / LEVEL_STEP_DB;
    }
    cost
}

/// The flow order of `items` (their features, `None` for a track with no analysis), as
/// indices into `items`. The first analysed item starts; the analysed items follow in
/// flow order; the unanalysed ones go last, in their input order.
pub fn order(items: &[Option<&MixFeatures>]) -> Vec<usize> {
    order_counted(items).0
}

/// [`order`], and how many 2-opt passes it ran.
pub(crate) fn order_counted(items: &[Option<&MixFeatures>]) -> (Vec<usize>, usize) {
    let analysed: Vec<usize> = (0..items.len()).filter(|&i| items[i].is_some()).collect();
    let rest = (0..items.len()).filter(|&i| items[i].is_none());
    if analysed.len() < 3 {
        return (analysed.into_iter().chain(rest).collect(), 0);
    }
    let features: Vec<&MixFeatures> = analysed.iter().filter_map(|&i| items[i]).collect();
    let n = features.len();
    let cost: Vec<f64> = (0..n * n)
        .map(|k| {
            let (from, to) = (k / n, k % n);
            if from == to {
                0.0
            } else {
                transition_cost(features[from], features[to])
            }
        })
        .collect();
    let mut path = greedy(n, &cost);
    let passes = two_opt(&mut path, n, &cost);
    let ordered = path.into_iter().map(|local| analysed[local]);
    (ordered.chain(rest).collect(), passes)
}

/// Nearest neighbour from 0; ties to the lowest index.
fn greedy(n: usize, cost: &[f64]) -> Vec<usize> {
    let mut path = Vec::with_capacity(n);
    let mut used = vec![false; n];
    let mut at = 0;
    used[0] = true;
    path.push(0);
    for _ in 1..n {
        let mut best: Option<(f64, usize)> = None;
        for next in 0..n {
            if used[next] {
                continue;
            }
            let step = cost[at * n + next];
            if best.is_none_or(|(least, _)| step < least) {
                best = Some((step, next));
            }
        }
        let (_, next) = best.expect("an unused track is left");
        used[next] = true;
        path.push(next);
        at = next;
    }
    path
}

/// Reverses runs of the path (never its first track) while that lowers the total cost.
/// The path is open: there is no edge after the last track. Returns the passes run.
fn two_opt(path: &mut [usize], n: usize, cost: &[f64]) -> usize {
    let m = path.len();
    let c = |a: usize, b: usize| cost[a * n + b];
    // forward[k]: the cost of the path's first k edges; backward[k]: of those edges
    // walked the other way, so a run's cost either way is a difference of two entries.
    let mut forward = vec![0.0; m];
    let mut backward = vec![0.0; m];
    let sums = |path: &[usize], forward: &mut [f64], backward: &mut [f64]| {
        for k in 1..m {
            forward[k] = forward[k - 1] + c(path[k - 1], path[k]);
            backward[k] = backward[k - 1] + c(path[k], path[k - 1]);
        }
    };
    sums(path, &mut forward, &mut backward);
    let mut passes = 0;
    while passes < MAX_PASSES {
        passes += 1;
        let mut improved = false;
        for i in 1..m - 1 {
            for j in i + 1..m {
                let inside_old = forward[j] - forward[i];
                let inside_new = backward[j] - backward[i];
                let mut old = c(path[i - 1], path[i]) + inside_old;
                let mut new = c(path[i - 1], path[j]) + inside_new;
                if j + 1 < m {
                    old += c(path[j], path[j + 1]);
                    new += c(path[i], path[j + 1]);
                }
                if new < old - MIN_GAIN {
                    path[i..=j].reverse();
                    sums(path, &mut forward, &mut backward);
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
    passes
}

/// The total cost of playing `items` in the given order (analysed neighbours only).
#[cfg(test)]
pub(crate) fn path_cost(items: &[&MixFeatures]) -> f64 {
    items
        .windows(2)
        .map(|pair| transition_cost(pair[0], pair[1]))
        .sum()
}

#[cfg(test)]
mod tests;
