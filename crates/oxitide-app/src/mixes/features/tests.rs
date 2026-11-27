//! The features of hand-built analyses and the distance over them. The builders here are
//! shared with the flow and sound tests.

use oxitide_audio::analysis::{
    EndMeasures, EndSummary, LevelCurve, StartMeasures, StartSummary, Tempo, EDGE_STEPS,
};

use super::*;

/// A valid stored analysis with the given mix inputs (the AutoMix edges are filler).
pub(crate) fn analysis(
    tempo: Option<(f64, f64)>,
    energy_db: Vec<f32>,
    brightness_hz: f64,
    low_end_db: f64,
) -> TrackAnalysis {
    let curve = |from_s: f64| LevelCurve {
        from_s,
        block_s: 0.05,
        db10: vec![-200; 600],
    };
    TrackAnalysis {
        duration_s: 2.0 * energy_db.len().max(2) as f64,
        end: EndMeasures {
            summary: Some(EndSummary {
                ending: EndingKind::HardStop,
                trailing_silence_s: 0.0,
                decline_s: 0.5,
                fade_start_s: 0.5,
                body_db: -20.0,
            }),
            silence_ms: vec![Some(0); EDGE_STEPS],
            levels: curve(30.0),
            grid: None,
            grid_from_s: 30.0,
        },
        start: StartMeasures {
            summary: Some(StartSummary {
                lead_silence_s: 0.0,
                cold_open: true,
                intro_s: 0.0,
                body_db: -20.0,
            }),
            silence_ms: vec![Some(0); EDGE_STEPS],
            levels: curve(0.0),
            grid: None,
        },
        tempo: tempo.map(|(bpm, confidence)| Tempo { bpm, confidence }),
        energy_db,
        brightness_hz,
        low_end_db,
    }
}

/// Features built directly: a flat curve at `level_db`, ends that cost nothing (a hard
/// stop at `level_db` into a cold open at `level_db`).
pub(crate) fn features(tempo: Option<f64>, level_db: f64, brightness_hz: f64) -> MixFeatures {
    MixFeatures {
        tempo,
        level_db,
        shape: [0.0; SHAPE_POINTS],
        brightness: brightness_hz.ln(),
        low_end_db: -12.0,
        closing: Some(Closing {
            ending: EndingKind::HardStop,
            decline_s: 0.5,
            body_db: level_db,
        }),
        opening: Some(Opening {
            cold_open: true,
            intro_s: 0.0,
            lead_silence_s: 0.0,
            body_db: level_db,
        }),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn the_features_come_from_the_stored_json() {
    let stored = analysis(Some((128.0, 0.8)), vec![-20.0; 40], 1_000.0, -9.5);
    let parsed = MixFeatures::from_json(&stored.to_json()).expect("a valid analysis");
    assert_eq!(parsed.tempo, Some(128.0));
    assert!(close(parsed.level_db, -20.0));
    assert!(
        close(parsed.brightness, 1_000_f64.ln()),
        "brightness is on a log scale"
    );
    assert!(close(parsed.low_end_db, -9.5));
    assert_eq!(parsed.closing.unwrap().ending, EndingKind::HardStop);
    let opening = parsed.opening.unwrap();
    assert!(opening.cold_open);
    assert!(close(opening.intro_s, 0.0));
    assert!(close(opening.lead_silence_s, 0.0));

    // Under the confidence floor there is no tempo; at the floor there is.
    let unsure = analysis(Some((128.0, 0.34)), vec![-20.0; 40], 1_000.0, -9.5);
    assert_eq!(MixFeatures::of(&unsure).tempo, None);
    let floor = analysis(
        Some((128.0, MIN_TEMPO_CONFIDENCE)),
        vec![-20.0; 40],
        1_000.0,
        -9.5,
    );
    assert_eq!(MixFeatures::of(&floor).tempo, Some(128.0));
    assert_eq!(
        MixFeatures::of(&analysis(None, vec![-20.0; 40], 1_000.0, -9.5)).tempo,
        None
    );

    // A silent track's 0 Hz is read at the floor, not as minus infinity.
    let silent = MixFeatures::of(&analysis(None, vec![-120.0; 4], 0.0, -60.0));
    assert!(close(silent.brightness, 20_f64.ln()));
    assert!(
        close(silent.level_db, ENERGY_FLOOR_DB),
        "silence is floored"
    );

    // What does not parse, or is not a valid analysis, gives nothing.
    assert!(MixFeatures::from_json("{}").is_none());
    let mut broken = stored.clone();
    broken.end.silence_ms.clear();
    assert!(MixFeatures::from_json(&broken.to_json()).is_none());
}

#[test]
fn the_shape_is_resampled_with_its_mean_removed() {
    // A build-up: 64 blocks rising from −40 to −8 dB, two silent blocks at the end.
    let mut energy: Vec<f32> = (0..64).map(|n| -40.0 + n as f32 * 0.5).collect();
    energy.extend([-120.0, -120.0]);
    let parsed = MixFeatures::of(&analysis(None, energy, 1_000.0, -9.5));
    let sum: f64 = parsed.shape.iter().map(|v| f64::from(*v)).sum();
    assert!(sum.abs() < 1e-3, "the mean is removed: {sum}");
    assert!(
        parsed.shape[0] < parsed.shape[SHAPE_POINTS / 2],
        "{:?}",
        parsed.shape
    );
    assert!(parsed.shape[1] > parsed.shape[0]);
    // The level is the mean of the floored blocks.
    let expected = ((0..64).map(|n| -40.0 + f64::from(n) * 0.5).sum::<f64>() - 120.0) / 66.0;
    assert!(close(parsed.level_db, expected), "{}", parsed.level_db);

    // The same curve louder has the same shape.
    let louder: Vec<f32> = (0..64).map(|n| -30.0 + n as f32 * 0.5).collect();
    let quieter: Vec<f32> = (0..64).map(|n| -50.0 + n as f32 * 0.5).collect();
    let a = MixFeatures::of(&analysis(None, louder, 1_000.0, -9.5));
    let b = MixFeatures::of(&analysis(None, quieter, 1_000.0, -9.5));
    for (x, y) in a.shape.iter().zip(&b.shape) {
        assert!((x - y).abs() < 1e-4);
    }

    // A curve shorter than the points repeats its blocks; an empty one is flat.
    let short = shape_of(&[-10.0, -30.0]);
    assert!(short[0] > 0.0 && short[SHAPE_POINTS - 1] < 0.0);
    assert_eq!(shape_of(&[]), [0.0; SHAPE_POINTS]);
}

#[test]
fn tempo_compares_octave_folded() {
    assert!(
        close(folded_octaves(60.0, 120.0), 0.0),
        "double is the same tempo"
    );
    assert!(close(folded_octaves(120.0, 60.0), 0.0));
    assert!(close(folded_octaves(80.0, 320.0), 0.0));
    let ninety = folded_octaves(90.0, 120.0);
    assert!(ninety > 0.4, "90 and 120 are not close: {ninety}");
    assert!(folded_octaves(118.0, 120.0) < 0.03);
    assert!(folded_octaves(59.0, 120.0) < 0.03, "near half is near");
}

/// A library whose level spreads by 10 dB and whose brightness spreads by half an
/// octave, with no tempo, so each scale is known.
fn spread_library() -> Vec<MixFeatures> {
    (0..20)
        .map(|n| {
            let up = n % 2 == 0;
            features(
                None,
                if up { -10.0 } else { -30.0 },
                if (n / 2) % 2 == 0 { 1_000.0 } else { 4_000.0 },
            )
        })
        .collect()
}

#[test]
fn every_term_is_standardised_over_the_library() {
    let library = spread_library();
    let scales = Scales::of(&library);
    assert!(close(scales.level, 10.0), "{scales:?}");
    assert!(close(scales.brightness, 4_f64.ln() / 2.0), "{scales:?}");
    assert!(close(scales.tempo, 1.0), "no tempo: the unit scale");

    // One standard deviation of level and one of brightness are the same distance: the
    // units do not decide (both weights are 1).
    assert!(close(W_LEVEL, W_BRIGHTNESS));
    let base = features(None, -20.0, 2_000.0);
    let louder = features(None, -10.0, 2_000.0);
    let brighter = features(None, -20.0, 2_000.0 * 2_f64);
    let by_level = distance(&base, &louder, &scales);
    let by_brightness = distance(&base, &brighter, &scales);
    assert!(
        close(by_level, by_brightness),
        "{by_level} vs {by_brightness}"
    );
    assert!(by_level > 0.0);

    // In a library ten times as spread, the same 10 dB is a tenth of the distance.
    let wide: Vec<MixFeatures> = library
        .iter()
        .map(|f| MixFeatures {
            level_db: (f.level_db + 20.0) * 10.0 - 20.0,
            ..f.clone()
        })
        .collect();
    let wide_scales = Scales::of(&wide);
    assert!(close(wide_scales.level, 100.0));
    let narrower = distance(&base, &louder, &wide_scales);
    assert!(narrower < by_level);
}

#[test]
fn the_distance_is_symmetric_zero_for_itself_and_drops_a_missing_tempo() {
    let library: Vec<MixFeatures> = (0..10)
        .map(|n| {
            features(
                Some(90.0 + f64::from(n) * 5.0),
                -20.0 + f64::from(n),
                2_000.0,
            )
        })
        .collect();
    let scales = Scales::of(&library);
    for a in &library {
        assert!(close(distance(a, a, &scales), 0.0));
        for b in &library {
            assert!(close(distance(a, b, &scales), distance(b, a, &scales)));
            assert!(distance(a, b, &scales) >= 0.0);
        }
    }

    // 60 and 120 BPM with everything else equal are at distance 0; 90 and 120 are not.
    let at = |bpm| features(Some(bpm), -20.0, 2_000.0);
    assert!(close(distance(&at(60.0), &at(120.0), &scales), 0.0));
    assert!(distance(&at(90.0), &at(120.0), &scales) > 0.5);

    // With no tempo on either side the tempo term drops out (and the rest is averaged
    // over the terms left, so a missing tempo is not "close").
    let none = features(None, -20.0, 2_000.0);
    assert!(close(distance(&none, &at(200.0), &scales), 0.0));
    let none_louder = features(None, -10.0, 2_000.0);
    let tempo_louder = features(Some(120.0), -10.0, 2_000.0);
    assert!(distance(&none, &none_louder, &scales) > 0.0);
    assert!(
        distance(&at(120.0), &tempo_louder, &scales) < distance(&none, &none_louder, &scales),
        "an equal tempo term lowers the mean"
    );
}

#[test]
fn a_library_with_no_spread_compares_unscaled() {
    let same = vec![features(Some(120.0), -20.0, 2_000.0); 5];
    let scales = Scales::of(&same);
    assert_eq!(scales, Scales::default());
    assert_eq!(Scales::of(std::iter::empty()), Scales::default());
}
