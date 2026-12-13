//! Fine beat alignment for beat-matched overlaps (AM2-D7). Beat This! marks
//! beats where a listener taps, which can sit 10–40 ms off the drum attacks,
//! and differently per track, while two drums 10 ms apart already flam. So
//! before a Phrase Blend is rendered, each track's attacks are located
//! relative to its own beats over the overlap (the peak of the
//! beat-synchronous average of its onset envelope: one drummer's jitter
//! averages out, the common offset does not), and the outgoing map moves by
//! the difference. A track without a clear common attack stays on its beats;
//! the other still moves onto its own attacks.

use super::dsp::{Svf, SvfMode};
use super::plan::TransitionScript;
use super::render::DeckAudio;
use super::stretch::TimeMap;

/// Envelope resolution.
const STEP_S: f64 = 0.001;
/// Attacks are searched within this of each beat.
const SEARCH_S: f64 = 0.05;
/// Context either side of the search span (the envelope's own normalisation).
const CONTEXT_S: f64 = 0.1;
/// A beat-synchronous average counts as a clear attack when its peak stands
/// this far over its mean.
const CLEAR: f64 = 1.6;
/// Fewest beats an average is taken over.
const MIN_BEATS: usize = 6;
/// A fainter average (clarity from `CLEAR_MIN`) is trusted when the first and
/// second halves of the beats, each on its own, put the attack within
/// `HALVES_AGREE_S` of each other: busy mixes flatten the average while the
/// offset stays steady (E1: on rock, a third of the blends fell under `CLEAR`
/// with offsets of 25–40 ms left in).
const CLEAR_MIN: f64 = 1.2;
const HALVES_AGREE_S: f64 = 0.006;
/// Spread of one track's attacks around their mean (a drummer's jitter).
const JITTER_S: f64 = 0.004;

/// The envelope's bands: (high-pass Hz, low-pass Hz, frame before s, frame
/// after s). Kick, snare body and hats carry the timing. The rise compares
/// a short frame just after each instant with a longer one before it (a
/// couple of the band's periods, so a held bass note reads as steady): it
/// peaks within a few milliseconds of an attack in every band alike.
const BANDS: [(f64, f64, f64, f64); 3] = [
    (0.0, 160.0, 0.020, 0.005),
    (300.0, 2000.0, 0.006, 0.003),
    (2500.0, 0.0, 0.003, 0.002),
];

/// Where one track's attacks sit relative to its beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attack {
    /// Attack minus beat (s).
    pub offset_s: f64,
    /// Peak of the average over its mean (≥ `CLEAR` is clear).
    pub clarity: f64,
}

/// What the alignment found and did.
#[derive(Debug, Clone, Default)]
pub struct Alignment {
    pub outgoing: Option<Attack>,
    pub incoming: Option<Attack>,
    /// The shift applied to the outgoing map over the overlap (s).
    pub applied_s: f64,
    /// Paired beats moved further, one by one, onto each other's own
    /// attacks, and the mean size of those moves (s).
    pub beats_moved: usize,
    pub mean_move_s: f64,
}

impl Alignment {
    pub fn summary(&self) -> String {
        let f = |a: Option<Attack>| {
            a.map_or("-".to_string(), |a| {
                format!("{:+.0}ms/{:.1}", a.offset_s * 1000.0, a.clarity)
            })
        };
        format!(
            "align out {} in {} shift {:+.0}ms, {} beats ±{:.0}ms",
            f(self.outgoing),
            f(self.incoming),
            self.applied_s * 1000.0,
            self.beats_moved,
            self.mean_move_s * 1000.0
        )
    }
}

/// Onset envelope of a deck over `[from_s, to_s)` on its own timeline, one
/// value per `STEP_S`: per band, log energy just after each instant minus
/// just before it (a rise that peaks on the attack itself, whatever the
/// band's frame), each band normalised by its mean over the span, summed.
fn envelope(d: &DeckAudio, from_s: f64, to_s: f64) -> Vec<f64> {
    let ch = d.channels.max(1);
    let rate = d.rate as f64;
    let frames = d.samples.len() / ch;
    let n_steps = ((to_s - from_s) / STEP_S).round().max(0.0) as usize;
    if n_steps == 0 {
        return Vec::new();
    }
    let longest = BANDS.iter().map(|b| b.2.max(b.3)).fold(0.0, f64::max);
    // Filter state settles over the lead-in before the first frame.
    let first = ((from_s - longest - 0.05 - d.start_s) * rate).floor() as isize;
    let last = ((to_s + longest - d.start_s) * rate).ceil() as isize;
    let mono: Vec<f64> = (first..last)
        .map(|i| {
            if i >= 0 && (i as usize) < frames {
                let s = &d.samples[i as usize * ch..i as usize * ch + ch];
                s.iter().map(|&v| v as f64).sum::<f64>() / ch as f64
            } else {
                0.0
            }
        })
        .collect();
    let mut total = vec![0f64; n_steps];
    for &(hp_hz, lp_hz, before_s, after_s) in &BANDS {
        let (mut hp, mut lp) = (Svf::default(), Svf::default());
        let mut sums = Vec::with_capacity(mono.len() + 1);
        sums.push(0f64);
        for &x in &mono {
            let mut v = x;
            if hp_hz > 0.0 {
                v = hp.process(v, rate, hp_hz, 0.707, SvfMode::High);
            }
            if lp_hz > 0.0 {
                v = lp.process(v, rate, lp_hz, 0.707, SvfMode::Low);
            }
            sums.push(sums.last().unwrap() + v * v);
        }
        let (fb, fa) = (
            (before_s * rate).round().max(1.0) as usize,
            (after_s * rate).round().max(1.0) as usize,
        );
        let at = |t: f64| -> usize {
            ((((t - d.start_s) * rate).round() as isize - first).max(0) as usize)
                .min(sums.len() - 1)
        };
        // A floor 30 dB under the band's mean: out of silence, the first
        // faint sample of an attack must not already count as the whole rise.
        let floor = 1e-3 * sums[sums.len() - 1] / (sums.len() - 1).max(1) as f64 + 1e-12;
        let energy = |from: usize, to: usize| -> f64 {
            let to = to.min(sums.len() - 1);
            let from = from.min(to);
            ((sums[to] - sums[from]) / (to - from).max(1) as f64 + floor).ln()
        };
        let rise: Vec<f64> = (0..n_steps)
            .map(|k| {
                let i = at(from_s + k as f64 * STEP_S);
                (energy(i, i + fa) - energy(i.saturating_sub(fb), i)).max(0.0)
            })
            .collect();
        let mean = rise.iter().sum::<f64>() / n_steps as f64;
        for (acc, v) in total.iter_mut().zip(rise) {
            *acc += v / (mean + 1e-6);
        }
    }
    total
}

/// Gaussian smoothing with standard deviation `sigma` steps.
fn smooth(x: &[f64], sigma: f64) -> Vec<f64> {
    let half = (3.0 * sigma).ceil() as isize;
    let kernel: Vec<f64> = (-half..=half)
        .map(|k| (-0.5 * (k as f64 / sigma).powi(2)).exp())
        .collect();
    (0..x.len() as isize)
        .map(|i| {
            let (mut sum, mut w) = (0.0, 0.0);
            for (j, kv) in (-half..=half).zip(&kernel) {
                let at = i + j;
                if at >= 0 && (at as usize) < x.len() {
                    sum += x[at as usize] * kv;
                    w += kv;
                }
            }
            sum / w.max(1e-12)
        })
        .collect()
}

/// Where a track's attacks sit relative to `beats` (times on its own
/// timeline): the peak of the beat-synchronous average of its onset
/// envelope within ±`SEARCH_S`.
pub fn attack_offset(d: &DeckAudio, beats: &[f64]) -> Option<Attack> {
    let span = ((2.0 * (SEARCH_S + CONTEXT_S)) / STEP_S).round() as usize;
    let mut avg = vec![0f64; span];
    let mut count = 0usize;
    for &t in beats {
        let env = envelope(d, t - SEARCH_S - CONTEXT_S, t + SEARCH_S + CONTEXT_S);
        if env.len() != span || env.iter().all(|&v| v == 0.0) {
            continue;
        }
        for (a, v) in avg.iter_mut().zip(env) {
            *a += v;
        }
        count += 1;
    }
    if count < MIN_BEATS {
        return None;
    }
    // Each attack is a spike a millisecond or two wide; a drummer's jitter
    // spreads them, so the average is smoothed to their centre.
    let avg = smooth(&avg, JITTER_S / STEP_S);
    let lo = (CONTEXT_S / STEP_S).round() as usize;
    let hi = span - lo;
    let mean = avg.iter().sum::<f64>() / span as f64;
    let (k, &top) = avg[lo..=hi.min(span - 1)]
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.total_cmp(y.1))?;
    let k = k + lo;
    // Sub-step peak by a parabola through the neighbours.
    let frac = if k > 0 && k + 1 < span {
        let (l, r) = (avg[k - 1], avg[k + 1]);
        let den = l - 2.0 * top + r;
        if den.abs() > 1e-12 {
            (0.5 * (l - r) / den).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    } else {
        0.0
    };
    Some(Attack {
        offset_s: (k as f64 + frac) * STEP_S - SEARCH_S - CONTEXT_S,
        clarity: if mean > 0.0 { top / mean } else { 0.0 },
    })
}

/// Whether a track's attack offset over `beats` can be acted on: a clear
/// average, or a fainter one that both halves of the beats agree on.
fn trusted(d: &DeckAudio, beats: &[f64], attack: Option<Attack>) -> bool {
    let Some(attack) = attack else {
        return false;
    };
    if attack.clarity >= CLEAR {
        return true;
    }
    if attack.clarity < CLEAR_MIN || beats.len() < 2 * MIN_BEATS {
        return false;
    }
    let (early, late) = beats.split_at(beats.len() / 2);
    match (attack_offset(d, early), attack_offset(d, late)) {
        (Some(x), Some(y)) => (x.offset_s - y.offset_s).abs() <= HALVES_AGREE_S,
        _ => false,
    }
}

/// A single beat's attack counts as clear when its peak stands this far over
/// the envelope's mean around it.
const CLEAR_ONE: f64 = 3.0;

/// Each beat's own attack time (on the track's timeline): the peak of the
/// onset envelope within ±`SEARCH_S` of the beat, when it stands clear of
/// the envelope around it; `None` otherwise. For the lab's check of how
/// closely beat times follow the drums, beat by beat.
pub fn beat_attacks(d: &DeckAudio, beats: &[f64]) -> Vec<Option<f64>> {
    let lo = (CONTEXT_S / STEP_S).round() as usize;
    beats
        .iter()
        .map(|&t| {
            let env = envelope(d, t - SEARCH_S - CONTEXT_S, t + SEARCH_S + CONTEXT_S);
            if env.len() <= 2 * lo + 2 {
                return None;
            }
            let env = smooth(&env, 1.0);
            let mean = env.iter().sum::<f64>() / env.len() as f64;
            let (k, &top) = env[lo..env.len() - lo]
                .iter()
                .enumerate()
                .max_by(|x, y| x.1.total_cmp(y.1))?;
            (mean > 0.0 && top / mean >= CLEAR_ONE)
                .then(|| t + (k + lo) as f64 * STEP_S - SEARCH_S - CONTEXT_S)
        })
        .collect()
}

/// A beat's own attack is used when it lies within this of where the
/// track's common offset puts it (further: likely another instrument's
/// onset).
const PER_BEAT_MAX_S: f64 = 0.015;

/// For each paired beat, how much later the outgoing track's own attack
/// falls than the incoming one's, beyond the tracks' common offsets (`a_off`,
/// `b_off`): a drummer's push and pull, which one offset per track cannot
/// follow (E1: 8–13 ms of spread on live drums). A side whose attack is not
/// clear, or too far from where the offset puts it, counts as on its beat.
fn per_beat_shifts(
    a: &DeckAudio,
    b: &DeckAudio,
    pairs: &[(usize, f64, f64)],
    a_off: f64,
    b_off: f64,
) -> Vec<f64> {
    let a_expect: Vec<f64> = pairs.iter().map(|p| p.1 + a_off).collect();
    let b_expect: Vec<f64> = pairs.iter().map(|p| p.2 + b_off).collect();
    let a_hits = beat_attacks(a, &a_expect);
    let b_hits = beat_attacks(b, &b_expect);
    let dev = |hit: &Option<f64>, expect: f64| {
        hit.map(|t| t - expect)
            .filter(|d| d.abs() <= PER_BEAT_MAX_S)
            .unwrap_or(0.0)
    };
    (0..pairs.len())
        .map(|k| dev(&a_hits[k], a_expect[k]) - dev(&b_hits[k], b_expect[k]))
        .collect()
}

/// The overlap's paired beats as (outgoing, incoming) positions on each
/// track's own timeline. Map points inside the overlap are the pairs (as
/// `phrase_blend` makes them).
pub fn paired_beats(script: &TransitionScript) -> Vec<(usize, f64, f64)> {
    let (o0, o1) = script.overlap;
    script
        .a_map
        .points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.0 >= o0 - 1e-6 && p.0 <= o1 + 1e-6)
        .map(|(i, &(t, a_t))| (i, a_t, script.b_entry_s + (t - script.b_start_t)))
        .collect()
}

/// The outgoing map moved over the overlap so both tracks' attacks, not
/// just their beats, coincide: first by the difference of the tracks' common
/// offsets, eased in over the glide before the overlap (a few milliseconds
/// over several seconds), then beat by beat onto each other's own attacks
/// (`per_beat_shifts`; between paired beats the map stays linear).
pub fn refine(script: &TransitionScript, a: &DeckAudio, b: &DeckAudio) -> (TimeMap, Alignment) {
    let pairs = paired_beats(script);
    let a_beats: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    let b_beats: Vec<f64> = pairs.iter().map(|p| p.2).collect();
    let outgoing = attack_offset(a, &a_beats);
    let incoming = attack_offset(b, &b_beats);
    // A side whose attacks are not clear stays on its beats (offset 0) while
    // the other side still moves onto its own attacks: two independent
    // offsets of ~15 ms leave ~21 ms between the drums, one ~15 ms
    // (E1: one side was unclear in two blends of three on rock).
    let side = |d: &DeckAudio, beats: &[f64], attack: Option<Attack>| {
        trusted(d, beats, attack).then(|| attack.map_or(0.0, |x| x.offset_s))
    };
    let clear = match (side(a, &a_beats, outgoing), side(b, &b_beats, incoming)) {
        (None, None) => None,
        (x, y) => Some((x.unwrap_or(0.0), y.unwrap_or(0.0))),
    };
    let mut applied_s = clear.map_or(0.0, |(x, y)| x - y);
    let (mut beats_moved, mut moved_sum) = (0usize, 0.0);
    let mut map = script.a_map.clone();
    // Ease the shift in over the points between script time 0 and the first
    // pair (the glide), so nothing before 0 changes; without such points
    // there is no room to ease, and the map stays.
    let first = pairs.first().map(|p| p.0);
    let start = map.points.iter().position(|p| p.0 >= 0.0);
    match (first, start, clear) {
        (Some(first), Some(start), Some((a_off, b_off))) if first > start => {
            let (t0, t1) = (map.points[start].0, map.points[first].0);
            for i in start + 1..map.points.len() {
                let w = ((map.points[i].0 - t0) / (t1 - t0).max(1e-9)).clamp(0.0, 1.0);
                map.points[i].1 += applied_s * w;
            }
            for (pair, shift) in pairs
                .iter()
                .zip(per_beat_shifts(a, b, &pairs, a_off, b_off))
            {
                if shift != 0.0 {
                    map.points[pair.0].1 += shift;
                    beats_moved += 1;
                    moved_sum += shift.abs();
                }
            }
            // Keep the map strictly increasing.
            for i in 1..map.points.len() {
                if map.points[i].1 <= map.points[i - 1].1 {
                    map.points[i].1 = map.points[i - 1].1 + 1e-4;
                }
            }
        }
        _ => applied_s = 0.0,
    }
    (
        map,
        Alignment {
            outgoing,
            incoming,
            applied_s,
            beats_moved,
            mean_move_s: if beats_moved > 0 {
                moved_sum / beats_moved as f64
            } else {
                0.0
            },
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Kick-like hits every `period` from `first`, `secs` long, stereo, each
    /// hit `jitter(k)` seconds off the grid.
    fn hits(first: f64, period: f64, secs: f64, jitter: impl Fn(usize) -> f64) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        let mut x = vec![0f32; n * 2];
        let mut k = 0;
        loop {
            let t = first + k as f64 * period + jitter(k);
            if t >= secs {
                break;
            }
            let i = (t * RATE as f64) as usize;
            for j in 0..900usize {
                if i + j >= n {
                    break;
                }
                let env = (-(j as f32) / 150.0).exp();
                let v =
                    0.6 * env * (2.0 * std::f32::consts::PI * 60.0 * j as f32 / RATE as f32).sin()
                        + 0.2 * env * if j % 2 == 0 { 1.0 } else { -1.0 };
                x[(i + j) * 2] += v;
                x[(i + j) * 2 + 1] += v;
            }
            k += 1;
        }
        x
    }

    #[test]
    fn finds_the_attacks_behind_the_beats_through_jitter() {
        // Hits 18 ms after the nominal beats, each ±6 ms off.
        let x = hits(1.018, 0.5, 12.0, |k| {
            [0.0, 0.006, -0.004, 0.002, -0.006][k % 5]
        });
        let d = DeckAudio {
            samples: &x,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let beats: Vec<f64> = (2..20).map(|k| 1.0 + 0.5 * k as f64).collect();
        let a = attack_offset(&d, &beats).expect("an attack");
        assert!((a.offset_s - 0.018).abs() < 0.003, "{a:?}");
        assert!(a.clarity >= CLEAR, "{a:?}");
    }

    #[test]
    fn the_envelope_peaks_on_the_attack() {
        let x = hits(1.0, 10.0, 2.0, |_| 0.0);
        let d = DeckAudio {
            samples: &x,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let env = envelope(&d, 0.97, 1.03);
        let k = (0..env.len())
            .max_by(|&i, &j| env[i].total_cmp(&env[j]))
            .unwrap();
        assert!((k as i64 - 30).abs() <= 1, "peak at {} ms", k as i64 - 30);
    }

    #[test]
    fn each_beat_moves_onto_the_other_drummers_own_attack() {
        // Both tracks hit ~10 ms after their beats on average, each drummer
        // pushing and pulling differently; one outgoing beat hides a hit far
        // off (another instrument's onset): it stays on its beat.
        let ja = [0.0, 0.008, -0.006, 0.004, 0.030];
        let jb = [0.005, -0.004, 0.0, -0.008, 0.002];
        let a = hits(1.01, 0.5, 8.0, |k| ja[k % 5]);
        let b = hits(1.01, 0.5, 8.0, |k| jb[k % 5]);
        let da = DeckAudio {
            samples: &a,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let db = DeckAudio {
            samples: &b,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let pairs: Vec<(usize, f64, f64)> = (0..12)
            .map(|k| (k, 1.0 + 0.5 * k as f64, 1.0 + 0.5 * k as f64))
            .collect();
        let shifts = per_beat_shifts(&da, &db, &pairs, 0.01, 0.01);
        for (k, s) in shifts.iter().enumerate() {
            let a_dev = if ja[k % 5].abs() <= PER_BEAT_MAX_S {
                ja[k % 5]
            } else {
                0.0
            };
            let want = a_dev - jb[k % 5];
            assert!((s - want).abs() < 0.002, "beat {k}: {s} vs {want}");
        }
    }

    fn noise(secs: usize) -> Vec<f32> {
        let mut s = 7u32;
        (0..RATE as usize * secs * 2)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.3
            })
            .collect()
    }

    #[test]
    fn a_clear_drummer_is_aligned_even_when_the_other_side_is_not() {
        use crate::automix2::plan::{DeckLanes, PlanReport, Recipe};
        // The outgoing drummer hits 18 ms after the beats; the incoming
        // side has nothing to find. (Silence: a held chord or noise can read
        // as "clear" over a dozen beats, clarity ~1.5–2.5, E1.)
        let a = hits(0.018, 0.5, 30.0, |_| 0.0);
        let b = vec![0f32; RATE as usize * 30 * 2];
        let da = DeckAudio {
            samples: &a,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let db = DeckAudio {
            samples: &b,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        // Output t plays the outgoing track at 10 + t; the incoming track
        // starts at t = 4; both pulses are 0.5 s, paired over t in [4, 10].
        let mut points = vec![(-120.0, -110.0)];
        points.extend((0..=20).map(|k| (0.5 * k as f64, 10.0 + 0.5 * k as f64)));
        let script = TransitionScript {
            recipe: Recipe::PhraseBlend,
            a_start_s: 10.0,
            a_map: TimeMap { points },
            a_end_t: 10.0,
            b_start_t: 4.0,
            b_entry_s: 0.0,
            end_t: 10.0,
            overlap: (4.0, 10.0),
            a: DeckLanes::unity(),
            b: DeckLanes::unity(),
            echo: None,
            report: PlanReport::default(),
        };
        let (map, al) = refine(&script, &da, &db);
        let b_beats: Vec<f64> = (0..=12).map(|k| 0.5 * k as f64).collect();
        assert!(!trusted(&db, &b_beats, al.incoming), "{al:?}");
        assert!((al.applied_s - 0.018).abs() < 0.003, "{al:?}");
        // Inside the overlap the outgoing attacks now land on the beats.
        for t in [5.0, 7.5, 9.5] {
            let pos = map.at(t);
            assert!((pos - (10.0 + t + 0.018)).abs() < 0.004, "{t}: {pos}");
        }
        // Before the glide's start nothing moved.
        assert!((map.at(-1.0) - 9.0).abs() < 1e-9);
    }

    #[test]
    fn steady_noise_has_no_clear_attack() {
        let x = noise(8);
        let d = DeckAudio {
            samples: &x,
            channels: 2,
            rate: RATE,
            start_s: 0.0,
        };
        let beats: Vec<f64> = (2..14).map(|k| 0.5 * k as f64).collect();
        let a = attack_offset(&d, &beats);
        assert!(a.is_none_or(|a| a.clarity < CLEAR), "{a:?}");
        assert!(!trusted(&d, &beats, a), "{a:?}");
    }
}
