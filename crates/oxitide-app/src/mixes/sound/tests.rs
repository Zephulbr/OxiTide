//! *Similar vibe*, the seeds, the flow bands and the sound shelves on hand-built rows and
//! features around a fixed "now".

use oxitide_local::mixes::MixArtist;

use super::*;
use crate::mixes::features::tests::features;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 20_833;

fn row(id: &str, album: Option<&str>, artist: Option<&str>) -> MixTrack {
    MixTrack {
        track: id.to_owned(),
        title: Some(format!("Song {id}")),
        added_at: 0,
        album: album.map(str::to_owned),
        album_artist: None,
        compilation: false,
        disc_number: None,
        track_number: None,
        year: None,
        genres: Vec::new(),
        artists: artist
            .map(|id| {
                vec![MixArtist {
                    id: id.to_owned(),
                    name: id.to_uppercase(),
                }]
            })
            .unwrap_or_default(),
        art: Some(format!("art-{id}")),
    }
}

/// `count` rows `<prefix>000`.., each on its own album and by its own artist.
fn rows(prefix: &str, count: usize) -> Vec<MixTrack> {
    (0..count)
        .map(|n| {
            let id = format!("{prefix}{n:03}");
            row(&id, Some(&format!("al-{id}")), Some(&format!("ar-{id}")))
        })
        .collect()
}

fn sound_of(entries: Vec<(&str, MixFeatures)>) -> SoundLibrary {
    let count = entries.len() as u64;
    SoundLibrary::new(
        count,
        entries
            .into_iter()
            .map(|(id, f)| (id.to_owned(), f))
            .collect(),
    )
}

/// A library of `count` tracks whose levels step by `step_db` from −40 dB; nothing else
/// differs. The first `count` rows of `rows("t", count)`.
fn level_line(count: usize, step_db: f64) -> (Vec<MixTrack>, SoundLibrary) {
    let tracks = rows("t", count);
    let sound = sound_of(
        tracks
            .iter()
            .enumerate()
            .map(|(n, track)| {
                (
                    track.track.as_str(),
                    features(None, -40.0 + step_db * n as f64, 2_000.0),
                )
            })
            .collect(),
    );
    (tracks, sound)
}

fn mix(answer: Similar) -> Shelf {
    match answer {
        Similar::Mix(shelf) => shelf,
        other => panic!("not a mix: {other:?}"),
    }
}

#[test]
fn similar_vibe_starts_with_its_seed_and_takes_the_nearest_tracks() {
    let (tracks, sound) = level_line(200, 0.1);
    let shelf = mix(similar(&tracks, &sound, "t100", true));
    assert_eq!(shelf.id, "similar:t100");
    assert_eq!(shelf.kind, MixKind::Similar);
    assert_eq!(shelf.parts.track.as_deref(), Some("t100"));
    assert_eq!(shelf.tracks[0], "t100", "the seed first");
    assert_eq!(shelf.tracks.len(), SIMILAR_LENGTH);
    // The 49 nearest: the 24 on each side, and one of the two 2.5 dB away.
    let mut members: Vec<usize> = shelf
        .tracks
        .iter()
        .map(|id| id[1..].parse().unwrap())
        .collect();
    members.sort_unstable();
    let inner: Vec<usize> = members
        .iter()
        .copied()
        .filter(|n| (76..=124).contains(n))
        .collect();
    assert_eq!(inner, (76..=124).collect::<Vec<_>>());
    let edge: Vec<usize> = members
        .iter()
        .copied()
        .filter(|n| !(76..=124).contains(n))
        .collect();
    assert!(edge == [75] || edge == [125], "{edge:?}");
    assert!(shelf.covers.len() <= 4);
    assert_eq!(shelf.covers[0], "art-t100");

    // The same input, the same mix.
    assert_eq!(mix(similar(&tracks, &sound, "t100", true)), shelf);
}

#[test]
fn similar_vibe_caps_each_album_and_artist() {
    // Twenty tracks close to the seed: twelve on the seed's album, eight by one artist.
    let mut tracks = vec![row("seed", Some("home"), Some("solo"))];
    for n in 0..12 {
        tracks.push(row(
            &format!("h{n:02}"),
            Some("home"),
            Some(&format!("x{n}")),
        ));
    }
    for n in 0..8 {
        tracks.push(row(
            &format!("b{n:02}"),
            Some(&format!("b-al{n}")),
            Some("band"),
        ));
    }
    // And fifteen more, each its own album and artist, a little farther.
    tracks.extend(rows("o", 15));
    let mut entries: Vec<(String, MixFeatures)> = Vec::new();
    for (n, track) in tracks.iter().enumerate() {
        let far = track.track.starts_with('o');
        let level = if far { -19.0 } else { -20.0 + n as f64 * 0.001 };
        entries.push((track.track.clone(), features(None, level, 2_000.0)));
    }
    // Spread the library so the closeness is clear in standardised units.
    for n in 0..40 {
        entries.push((format!("far{n}"), features(None, -60.0 + n as f64, 2_000.0)));
    }
    let sound = SoundLibrary::new(entries.len() as u64, entries);
    let shelf = mix(similar(&tracks, &sound, "seed", true));
    let count = |prefix: &str| {
        shelf
            .tracks
            .iter()
            .filter(|id| id.starts_with(prefix))
            .count()
    };
    assert_eq!(
        count("h"),
        SIMILAR_PER_ALBUM - 1,
        "the seed is on that album too"
    );
    assert_eq!(count("b"), SIMILAR_PER_ARTIST);
    assert_eq!(count("o"), 15);
    assert_eq!(shelf.tracks.len(), 1 + 1 + 4 + 15);
}

#[test]
fn similar_vibe_needs_ten_neighbours_within_the_cap() {
    // Ten tracks near the seed, the rest of the library far away in level.
    let tracks = rows("t", 60);
    let entries = |near: usize| -> SoundLibrary {
        sound_of(
            tracks
                .iter()
                .enumerate()
                .map(|(n, track)| {
                    let far = n > near;
                    let level = if far { 100.0 + n as f64 } else { -20.0 };
                    let brightness = if far { 16_000.0 } else { 2_000.0 };
                    (track.track.as_str(), features(None, level, brightness))
                })
                .collect(),
        )
    };
    // t000 is the seed; t001..=t010 are its ten neighbours.
    let ten = entries(10);
    let shelf = mix(similar(&tracks, &ten, "t000", true));
    assert_eq!(shelf.tracks.len(), 11, "the far tracks are past the cap");
    let nine = entries(9);
    match similar(&tracks, &nine, "t000", true) {
        Similar::Empty(shelf, reason) => {
            assert_eq!(reason, EmptyReason::TooFew);
            assert_eq!(shelf.id, "similar:t000");
            assert!(shelf.tracks.is_empty());
            assert_eq!(shelf.parts.track.as_deref(), Some("t000"));
        }
        other => panic!("{other:?}"),
    }
    // The cap is in standardised units: what is far is far for this library.
    let scales = &ten.scales;
    let near = ten.of("t001").unwrap();
    let far = ten.of("t030").unwrap();
    let seed = ten.of("t000").unwrap();
    assert!(distance(seed, near, scales) <= SIMILAR_MAX_DISTANCE);
    assert!(distance(seed, far, scales) > SIMILAR_MAX_DISTANCE);
}

#[test]
fn similar_vibe_says_why_it_is_empty() {
    let (mut tracks, sound) = level_line(40, 0.1);
    tracks.push(row("new", None, None));
    let empty_reason = |answer| match answer {
        Similar::Empty(_, reason) => reason,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        empty_reason(similar(&tracks, &sound, "new", true)),
        EmptyReason::SeedNotAnalysed
    );
    assert_eq!(
        empty_reason(similar(&tracks, &sound, "new", false)),
        EmptyReason::AnalysisOff
    );
    assert_eq!(similar(&tracks, &sound, "gone", true), Similar::Missing);
    assert_eq!(EmptyReason::SeedNotAnalysed.as_str(), "seed_not_analysed");
    assert_eq!(EmptyReason::TooFew.as_str(), "too_few");
    assert_eq!(EmptyReason::AnalysisOff.as_str(), "analysis_off");
    assert_eq!(similar_seed("similar:abc"), Some("abc"));
    assert_eq!(similar_seed("similar:"), None);
    assert_eq!(similar_seed("genre:rock"), None);
}

fn play(id: &str, at: i64, completed: bool) -> Play {
    Play {
        track: TrackRef::new("local", id).unwrap(),
        at,
        completed,
    }
}

#[test]
fn the_seeds_are_the_most_played_analysed_tracks_of_two_weeks_one_per_artist() {
    let mut tracks = rows("t", 6);
    tracks[1].artists = tracks[0].artists.clone();
    tracks.push(row("unanalysed", None, Some("ar-u")));
    let sound = sound_of(
        tracks
            .iter()
            .take(6)
            .map(|track| (track.track.as_str(), features(None, -20.0, 2_000.0)))
            .collect(),
    );
    let mut plays = Vec::new();
    for _ in 0..3 {
        plays.push(play("t001", NOW - 100, true));
    }
    plays.push(play("t000", NOW - 100, true));
    for _ in 0..2 {
        plays.push(play("t002", NOW - 100, true));
    }
    // Older than two weeks, not completed, unanalysed or another source: none count.
    for _ in 0..5 {
        plays.push(play("t003", NOW - 15 * DAY_SECS, true));
        plays.push(play("t004", NOW - 100, false));
        plays.push(play("unanalysed", NOW - 100, true));
        plays.push(Play {
            track: TrackRef::tidal(5),
            at: NOW - 100,
            completed: true,
        });
    }
    plays.push(play("t005", NOW - 14 * DAY_SECS, true));
    let found: Vec<&str> = seeds(&tracks, &plays, &sound, NOW, DAY)
        .into_iter()
        .map(|track| track.track.as_str())
        .collect();
    // t001 (3 plays) wins its artist over t000 (1 play); then t002 (2), t005 (1).
    assert_eq!(found, ["t001", "t002", "t005"]);
}

#[test]
fn ties_between_seeds_follow_the_days_shuffle() {
    let tracks = rows("t", 30);
    let sound = sound_of(
        tracks
            .iter()
            .map(|track| (track.track.as_str(), features(None, -20.0, 2_000.0)))
            .collect(),
    );
    let plays: Vec<Play> = tracks
        .iter()
        .map(|t| play(&t.track, NOW - 100, true))
        .collect();
    let first = |day| seeds(&tracks, &plays, &sound, NOW, day)[0].track.clone();
    assert_eq!(first(DAY), first(DAY));
    let days: std::collections::HashSet<String> = (0..10).map(|d| first(DAY + d)).collect();
    assert!(days.len() > 1, "another day, another first seed");
}

/// `count` analysed tracks whose levels and tempos spread evenly.
fn spread(count: usize, quiet: bool) -> (Vec<MixTrack>, SoundLibrary) {
    let tracks = rows("t", count);
    let sound = sound_of(
        tracks
            .iter()
            .enumerate()
            .map(|(n, track)| {
                let x = n as f64 / count as f64;
                let level = if quiet {
                    -45.0 + 5.0 * x
                } else {
                    -35.0 + 30.0 * x
                };
                (
                    track.track.as_str(),
                    features(Some(80.0 + 80.0 * x), level, 2_000.0),
                )
            })
            .collect(),
    );
    (tracks, sound)
}

fn levels(members: &[&MixTrack], sound: &SoundLibrary) -> Vec<f64> {
    members
        .iter()
        .map(|track| sound.of(&track.track).unwrap().level_db)
        .collect()
}

#[test]
fn the_bands_are_the_librarys_terciles() {
    let (tracks, sound) = spread(90, false);
    let found = bands(&tracks, &sound);
    let names: Vec<Band> = found.iter().map(|(band, _)| *band).collect();
    assert_eq!(names, [Band::Calm, Band::Steady, Band::Lively]);
    for (_, members) in &found {
        assert_eq!(members.len(), 30);
    }
    let max = |v: Vec<f64>| v.into_iter().fold(f64::MIN, f64::max);
    let min = |v: Vec<f64>| v.into_iter().fold(f64::MAX, f64::min);
    assert!(max(levels(&found[0].1, &sound)) < min(levels(&found[1].1, &sound)));
    assert!(max(levels(&found[1].1, &sound)) < min(levels(&found[2].1, &sound)));

    // A quiet library (5 dB from end to end) still has three bands of its own.
    let (tracks, sound) = spread(90, true);
    assert_eq!(bands(&tracks, &sound).len(), 3);

    // Under 25 a band is left out: 74 tracks cut 24 / 25 / 25.
    let (tracks, sound) = spread(74, false);
    let names: Vec<Band> = bands(&tracks, &sound)
        .iter()
        .map(|(band, _)| *band)
        .collect();
    assert_eq!(names, [Band::Steady, Band::Lively]);
    let (tracks, sound) = spread(60, false);
    assert!(bands(&tracks, &sound).is_empty());
}

#[test]
fn nothing_shows_under_a_hundred_analysed_tracks() {
    let (mut tracks, sound) = spread(SOUND_MIN_ANALYSED - 1, false);
    // Unanalysed tracks do not count.
    tracks.extend(rows("u", 50));
    assert!(compute(&tracks, &[], &sound, NOW, DAY).is_empty());

    let (tracks, sound) = spread(SOUND_MIN_ANALYSED, false);
    let shelves = compute(&tracks, &[], &sound, NOW, DAY);
    let ids: Vec<&str> = shelves.iter().map(|shelf| shelf.id.as_str()).collect();
    assert_eq!(
        ids,
        ["flow:calm", "flow:steady", "flow:lively"],
        "no plays: no seeds"
    );
    for shelf in &shelves {
        assert_eq!(shelf.kind, MixKind::Flow);
        assert!(shelf.tracks.len() <= FLOW_LENGTH);
        assert!(shelf.tracks.len() >= MIN_BAND_TRACKS);
    }
    assert_eq!(shelves[0].parts.band, Some(Band::Calm));
}

#[test]
fn a_flow_mix_is_the_days_pick_of_its_band_in_flow_order() {
    let (tracks, sound) = spread(300, false);
    let today = compute(&tracks, &[], &sound, NOW, DAY);
    let calm = today.iter().find(|shelf| shelf.id == "flow:calm").unwrap();
    assert_eq!(calm.tracks.len(), FLOW_LENGTH, "a band of 100 gives 50");
    assert_eq!(
        compute(&tracks, &[], &sound, NOW, DAY),
        today,
        "stable for the day"
    );
    let tomorrow = compute(&tracks, &[], &sound, NOW, DAY + 1);
    assert_ne!(
        tomorrow
            .iter()
            .find(|shelf| shelf.id == "flow:calm")
            .unwrap()
            .tracks,
        calm.tracks
    );
    // The flow order starts from the first of the day's pick of the band.
    let band = bands(&tracks, &sound).remove(0).1;
    let picked = shuffled(band, seed(DAY, "flow:calm"));
    assert_eq!(calm.tracks[0], picked[0].track);
    let mut members = calm.tracks.clone();
    members.sort();
    let mut expected: Vec<String> = picked[..FLOW_LENGTH]
        .iter()
        .map(|track| track.track.clone())
        .collect();
    expected.sort();
    assert_eq!(members, expected, "the pick's first fifty");
}

#[test]
fn home_lists_similar_vibe_from_the_seeds_before_the_flow_mixes() {
    let (tracks, sound) = spread(150, false);
    let plays = vec![
        play("t010", NOW - 100, true),
        play("t010", NOW - 200, true),
        play("t120", NOW - 300, true),
        play("t070", NOW - 400, true),
    ];
    let shelves = compute(&tracks, &plays, &sound, NOW, DAY);
    let ids: Vec<&str> = shelves.iter().map(|shelf| shelf.id.as_str()).collect();
    assert_eq!(ids[0], "similar:t010", "the most played seed first");
    assert!(
        ids[1] == "similar:t120" || ids[1] == "similar:t070",
        "then one of the tied seeds: {ids:?}"
    );
    assert_eq!(
        ids.iter().filter(|id| id.starts_with("similar:")).count(),
        SIMILAR_SHELVES
    );
    assert_eq!(&ids[2..], ["flow:calm", "flow:steady", "flow:lively"]);
    for shelf in &shelves[..2] {
        assert!(shelf.tracks.len() > SIMILAR_MIN_NEIGHBOURS);
    }
}

#[test]
fn a_seed_with_too_few_neighbours_is_passed_over() {
    let (mut tracks, mut sound) = spread(120, false);
    // An outlier: far from every track in every term.
    tracks.push(row("odd", None, Some("ar-odd")));
    sound = SoundLibrary::new(
        sound.rows + 1,
        sound
            .features
            .into_iter()
            .chain([("odd".to_owned(), features(Some(97.0), 30.0, 15_000.0))])
            .collect(),
    );
    let plays = vec![
        play("odd", NOW - 100, true),
        play("odd", NOW - 100, true),
        play("t050", NOW - 100, true),
    ];
    let shelves = compute(&tracks, &plays, &sound, NOW, DAY);
    let similar: Vec<&str> = shelves
        .iter()
        .filter(|shelf| shelf.kind == MixKind::Similar)
        .map(|shelf| shelf.id.as_str())
        .collect();
    assert_eq!(similar, ["similar:t050"]);
}

#[test]
fn the_analysed_count_recomputes_past_a_step_or_across_the_minimum() {
    assert!(!needs_recompute(0, 0));
    assert!(!needs_recompute(0, ANALYSED_STEP - 1));
    assert!(needs_recompute(0, ANALYSED_STEP));
    assert!(!needs_recompute(110, 130));
    assert!(needs_recompute(110, 135));
    assert!(needs_recompute(90, 100), "crossing the minimum");
    assert!(needs_recompute(100, 99), "and back");
    assert!(needs_recompute(150, 120), "shrinking counts too");
}
