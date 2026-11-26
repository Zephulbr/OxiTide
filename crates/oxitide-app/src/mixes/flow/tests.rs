//! The transition cost and the flow order on hand-built features.

use std::time::{Duration, Instant};

use super::*;
use crate::mixes::features::tests::features;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn ending(kind: EndingKind, decline_s: f64, base: &MixFeatures) -> MixFeatures {
    MixFeatures {
        closing: Some(Closing {
            ending: kind,
            decline_s,
            body_db: base.level_db,
        }),
        ..base.clone()
    }
}

fn opening(cold_open: bool, intro_s: f64, base: &MixFeatures) -> MixFeatures {
    MixFeatures {
        opening: Some(Opening {
            cold_open,
            intro_s,
            lead_silence_s: 0.0,
            body_db: base.level_db,
        }),
        ..base.clone()
    }
}

#[test]
fn the_cost_adds_the_tempo_step_the_level_step_and_the_ends() {
    let base = features(Some(120.0), -20.0, 2_000.0);
    assert!(
        close(transition_cost(&base, &base), 0.0),
        "a hard stop into a cold open"
    );

    // Tempo: 0.1 octave costs 1; double tempo costs nothing; no tempo skips the term.
    let faster = features(Some(120.0 * 2_f64.powf(0.1)), -20.0, 2_000.0);
    assert!(close(transition_cost(&base, &faster), 1.0));
    let double = features(Some(240.0), -20.0, 2_000.0);
    assert!(close(transition_cost(&base, &double), 0.0));
    let untimed = features(None, -20.0, 2_000.0);
    assert!(close(transition_cost(&untimed, &faster), 0.0));

    // Level: the end body against the start body, 6 dB per unit, either way.
    let louder = features(Some(120.0), -8.0, 2_000.0);
    assert!(close(transition_cost(&base, &louder), 2.0));
    assert!(close(transition_cost(&louder, &base), 2.0));

    // The ends: a long fade into a long quiet intro is the worst pair; a fade into a
    // plain opening costs nothing.
    let long_fade = ending(EndingKind::FadeOut, 12.0, &base);
    let fade = ending(EndingKind::FadeOut, 5.0, &base);
    let slow = opening(false, 10.0, &base);
    let plain = opening(false, 1.0, &base);
    assert!(close(transition_cost(&long_fade, &slow), 1.5));
    assert!(close(transition_cost(&fade, &slow), 0.5));
    assert!(close(transition_cost(&fade, &plain), 0.0));
    assert!(
        close(transition_cost(&long_fade, &base), 0.75),
        "into a cold open"
    );
    let sparse = ending(EndingKind::Sparse, 2.0, &base);
    let ring = ending(EndingKind::RingOut, 2.0, &base);
    assert!(close(transition_cost(&sparse, &plain), 0.0));
    assert!(close(transition_cost(&ring, &base), 0.25));
    assert!(
        close(transition_cost(&base, &slow), 0.75),
        "a hard stop into a long intro"
    );

    // Leading silence counts as intro.
    let silent_lead = MixFeatures {
        opening: Some(Opening {
            cold_open: false,
            intro_s: 3.0,
            lead_silence_s: 6.0,
            body_db: -20.0,
        }),
        ..base.clone()
    };
    assert_eq!(
        open_class(silent_lead.opening.as_ref().unwrap()),
        OpenClass::LongIntro
    );

    // A side with no summary: the unknown ends cost, no level step.
    let unknown = MixFeatures {
        closing: None,
        ..louder.clone()
    };
    assert!(close(transition_cost(&unknown, &base), UNKNOWN_ENDS_COST));
}

/// Tracks that differ only by level, so the cost of a step is `|Δlevel| / 6`.
fn by_level(levels_db: &[f64]) -> Vec<MixFeatures> {
    levels_db
        .iter()
        .map(|level| features(None, *level, 2_000.0))
        .collect()
}

fn best_cost(items: &[MixFeatures]) -> f64 {
    fn permute(rest: &mut Vec<usize>, at: usize, items: &[MixFeatures], best: &mut f64) {
        if at == rest.len() {
            let chain: Vec<&MixFeatures> = std::iter::once(0)
                .chain(rest.iter().copied())
                .map(|i| &items[i])
                .collect();
            *best = best.min(path_cost(&chain));
            return;
        }
        for k in at..rest.len() {
            rest.swap(at, k);
            permute(rest, at + 1, items, best);
            rest.swap(at, k);
        }
    }
    let mut rest: Vec<usize> = (1..items.len()).collect();
    let mut best = f64::INFINITY;
    permute(&mut rest, 0, items, &mut best);
    best
}

#[test]
fn two_opt_finds_the_best_chain_the_greedy_start_misses() {
    // Same level, no tempo: only the ends cost. S ends on a hard stop; X opens cold and
    // ends on a long fade; Y opens plainly and stops hard; Z has a long intro and rings
    // out. Greedy from S takes the free S → X, then X → Y (0.25), then Y → Z (0.75): 1.0.
    // The best is S → Z (0.75) → Y (0) → X (0): 0.75, one reversal away.
    let base = features(None, -20.0, 2_000.0);
    let track = |end: EndingKind, decline_s: f64, cold: bool, intro_s: f64| {
        opening(cold, intro_s, &ending(end, decline_s, &base))
    };
    let items = vec![
        track(EndingKind::HardStop, 0.5, true, 0.0),
        track(EndingKind::FadeOut, 12.0, true, 0.0),
        track(EndingKind::HardStop, 0.5, false, 1.0),
        track(EndingKind::RingOut, 2.0, false, 10.0),
    ];
    let refs: Vec<Option<&MixFeatures>> = items.iter().map(Some).collect();
    let n = items.len();
    let cost: Vec<f64> = (0..n * n)
        .map(|k| transition_cost(&items[k / n], &items[k % n]))
        .collect();
    let greedy_path = greedy(n, &cost);
    assert_eq!(greedy_path, [0, 1, 2, 3]);
    let greedy_chain: Vec<&MixFeatures> = greedy_path.iter().map(|&i| &items[i]).collect();
    assert!(close(path_cost(&greedy_chain), 1.0));

    let (ordered, passes) = order_counted(&refs);
    assert_eq!(ordered, [0, 3, 2, 1]);
    assert!(passes >= 1);
    let chain: Vec<&MixFeatures> = ordered.iter().map(|&i| &items[i]).collect();
    assert!(close(path_cost(&chain), 0.75), "{}", path_cost(&chain));
    assert!(close(path_cost(&chain), best_cost(&items)));
}

#[test]
fn a_shuffled_line_comes_back_in_order_from_its_start() {
    // Eight levels on a line, given out of order with the quietest first: the best chain
    // walks up the line.
    let items = by_level(&[-40.0, -16.0, -32.0, -12.0, -36.0, -24.0, -28.0, -20.0]);
    let refs: Vec<Option<&MixFeatures>> = items.iter().map(Some).collect();
    let ordered = order(&refs);
    let levels: Vec<f64> = ordered.iter().map(|&i| items[i].level_db).collect();
    assert_eq!(
        levels,
        [-40.0, -36.0, -32.0, -28.0, -24.0, -20.0, -16.0, -12.0]
    );
    let chain: Vec<&MixFeatures> = ordered.iter().map(|&i| &items[i]).collect();
    assert!(close(path_cost(&chain), best_cost(&items)));
}

#[test]
fn the_order_is_deterministic_and_keeps_unanalysed_tracks_last_in_their_order() {
    let items = by_level(&[-20.0, -10.0, -30.0, -15.0]);
    let refs = vec![
        None,
        Some(&items[0]),
        None,
        Some(&items[1]),
        Some(&items[2]),
        None,
        Some(&items[3]),
    ];
    let first = order(&refs);
    assert_eq!(first, order(&refs), "the same input, the same order");
    assert_eq!(first[0], 1, "the first analysed track starts");
    assert_eq!(
        &first[4..],
        [0, 2, 5],
        "the unanalysed ones last, in their order"
    );
    let mut sorted = first.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..refs.len()).collect::<Vec<_>>());

    // Fewer than three analysed: nothing to arrange.
    assert_eq!(order(&[None, Some(&items[0]), Some(&items[1])]), [1, 2, 0]);
    assert!(order(&[]).is_empty());
}

/// A fixed pseudo-random sequence (an LCG), so the large case is the same every run.
fn lcg(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 11) as f64 / (1_u64 << 53) as f64
}

#[test]
fn a_hundred_tracks_order_quickly_and_no_worse_than_greedy() {
    let mut state = 7;
    let kinds = [
        EndingKind::HardStop,
        EndingKind::RingOut,
        EndingKind::FadeOut,
        EndingKind::Sparse,
    ];
    let items: Vec<MixFeatures> = (0..100)
        .map(|n| {
            let tempo = (lcg(&mut state) > 0.1).then(|| 70.0 + 110.0 * lcg(&mut state));
            let base = features(tempo, -30.0 + 20.0 * lcg(&mut state), 2_000.0);
            let ended = ending(kinds[n % 4], 12.0 * lcg(&mut state), &base);
            opening(lcg(&mut state) > 0.5, 12.0 * lcg(&mut state), &ended)
        })
        .collect();
    let refs: Vec<Option<&MixFeatures>> = items.iter().map(Some).collect();
    let started = Instant::now();
    let (ordered, passes) = order_counted(&refs);
    let took = started.elapsed();
    // Measured at a few ms in a debug build; the bound leaves room for a loaded machine.
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(passes <= MAX_PASSES);
    assert_eq!(ordered, order(&refs), "deterministic");
    let mut sorted = ordered.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..100).collect::<Vec<_>>());

    let n = items.len();
    let cost: Vec<f64> = (0..n * n)
        .map(|k| {
            if k / n == k % n {
                0.0
            } else {
                transition_cost(&items[k / n], &items[k % n])
            }
        })
        .collect();
    let greedy_chain: Vec<&MixFeatures> = greedy(n, &cost).iter().map(|&i| &items[i]).collect();
    let chain: Vec<&MixFeatures> = ordered.iter().map(|&i| &items[i]).collect();
    assert!(path_cost(&chain) <= path_cost(&greedy_chain) + 1e-9);
    assert_eq!(ordered[0], 0, "the start stays first");
}
