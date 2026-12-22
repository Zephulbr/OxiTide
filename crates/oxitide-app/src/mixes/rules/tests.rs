//! The shelf rules on hand-built tracks and plays around a fixed "now".

use oxitide_local::mixes::MixArtist;

use super::*;

/// 2027-01-15 08:00:00 UTC. Nothing here reads a clock.
const NOW: i64 = 1_799_999_999 + 1;

/// By one of ten artists, by the last character of its id: a genre needs several.
fn track(id: &str) -> MixTrack {
    let last = &id[id.len() - 1..];
    MixTrack {
        track: id.to_owned(),
        title: Some(format!("Song {id}")),
        added_at: 0,
        album: None,
        album_artist: None,
        compilation: false,
        disc_number: None,
        track_number: None,
        year: None,
        genres: Vec::new(),
        artists: vec![MixArtist {
            id: format!("by-{last}"),
            name: format!("Band {last}"),
        }],
        art: None,
    }
}

fn added(id: &str, at: i64) -> MixTrack {
    MixTrack {
        added_at: at,
        ..track(id)
    }
}

fn on_album(id: &str, album: &str, number: u32, at: i64) -> MixTrack {
    MixTrack {
        album: Some(album.to_owned()),
        track_number: Some(number),
        added_at: at,
        ..track(id)
    }
}

fn with_genres(id: &str, genres: &[&str]) -> MixTrack {
    MixTrack {
        genres: genres.iter().map(|genre| (*genre).to_owned()).collect(),
        ..track(id)
    }
}

fn from_year(id: &str, year: Option<u32>) -> MixTrack {
    MixTrack { year, ..track(id) }
}

fn by(id: &str, artist: &str, name: &str) -> MixTrack {
    MixTrack {
        artists: vec![MixArtist {
            id: artist.to_owned(),
            name: name.to_owned(),
        }],
        ..track(id)
    }
}

fn local(id: &str) -> TrackRef {
    TrackRef::new("local", id).unwrap()
}

fn play(id: &str, at: i64, completed: bool) -> Play {
    Play {
        track: local(id),
        at,
        completed,
    }
}

/// The UTC day (offset 0, the day starting at midnight).
fn utc(now: i64) -> i64 {
    day_of(now, 0, 0)
}

fn ids(tracks: &[&MixTrack]) -> Vec<String> {
    tracks.iter().map(|track| track.track.clone()).collect()
}

/// `count` tracks `<prefix>000`.. with `make` applied.
fn many(prefix: &str, count: usize, make: impl Fn(&str) -> MixTrack) -> Vec<MixTrack> {
    (0..count)
        .map(|n| make(&format!("{prefix}{n:03}")))
        .collect()
}

// --- recently added -----------------------------------------------------------

#[test]
fn recently_added_lists_the_newest_albums_first_with_their_tracks_in_album_order() {
    let tracks = vec![
        on_album("old2", "old", 2, 100),
        on_album("old1", "old", 1, 100),
        // Added in two sittings: the album's newest track places it.
        on_album("new2", "new", 2, 900),
        on_album("new1", "new", 1, 500),
        added("loose", 700),
    ];
    assert_eq!(
        ids(&recently_added(&tracks)),
        ["new1", "new2", "loose", "old1", "old2"]
    );
}

#[test]
fn recently_added_breaks_ties_by_album_and_cuts_at_the_mix_length_by_whole_albums() {
    let mut tracks = Vec::new();
    // Two albums of 60 tracks added at the same time: both cannot fit.
    for album in ["b", "a"] {
        for n in 0..60 {
            tracks.push(on_album(&format!("{album}{n:02}"), album, n + 1, 1_000));
        }
    }
    let mix = recently_added(&tracks);
    assert_eq!(mix.len(), 60, "the second album is left whole out");
    assert!(mix.iter().all(|track| track.album.as_deref() == Some("a")));
    assert_eq!(mix[0].track, "a00");

    // One album longer than the limit is cut at it.
    let long: Vec<MixTrack> = (0..150)
        .map(|n| on_album(&format!("t{n:03}"), "long", n + 1, 5))
        .collect();
    assert_eq!(recently_added(&long).len(), MIX_LENGTH);
}

#[test]
fn recently_added_of_no_tracks_is_nothing() {
    assert!(recently_added(&[]).is_empty());
}

// --- on repeat ------------------------------------------------------------------

#[test]
fn on_repeat_counts_completed_plays_in_the_last_thirty_days() {
    let edge = NOW - ON_REPEAT_DAYS * DAY_SECS;
    let tracks = vec![
        track("a"),
        track("b"),
        track("c"),
        track("d"),
        track("e"),
        track("f"),
    ];
    let plays = vec![
        // a: three plays inside the window.
        play("a", NOW - 100, true),
        play("a", NOW - 200, true),
        play("a", NOW - 300, true),
        // b: two, the older exactly on the edge (still inside).
        play("b", NOW - 100, true),
        play("b", edge, true),
        // c: the edge's second before it does not count: one play only.
        play("c", NOW - 100, true),
        play("c", edge - 1, true),
        // d: plays that were not completed do not count.
        play("d", NOW - 100, false),
        play("d", NOW - 200, false),
        // e: two completed plays, newer than b's, so it ranks above b.
        play("e", NOW - 10, true),
        play("e", NOW - 20, true),
    ];
    let stats = PlayStats::new(&plays, NOW);
    assert_eq!(ids(&on_repeat(&tracks, &stats)), ["a", "e", "b"]);
    assert_eq!(stats.of("c").recent_completed, 1);
    assert_eq!(stats.of("d").plays, 2);
    assert_eq!(stats.of("f"), Tally::default());
}

#[test]
fn on_repeat_ignores_other_sources_and_tracks_that_left_the_library() {
    let tracks = vec![track("7")];
    let plays = vec![
        // The same id on TIDAL is another track.
        Play {
            track: TrackRef::tidal(7),
            at: NOW - 1,
            completed: true,
        },
        Play {
            track: TrackRef::tidal(7),
            at: NOW - 2,
            completed: true,
        },
        // A local track no longer in the index.
        play("gone", NOW - 1, true),
        play("gone", NOW - 2, true),
        play("7", NOW - 3, true),
    ];
    let stats = PlayStats::new(&plays, NOW);
    assert!(
        on_repeat(&tracks, &stats).is_empty(),
        "one local play is not repeat"
    );
    assert_eq!(stats.of("7").plays, 1);
    // The dangling record is counted but never listed: the rules start from the library.
    assert_eq!(stats.of("gone").plays, 2);
}

#[test]
fn on_repeat_ranks_ties_by_the_latest_play_then_id() {
    let tracks = vec![track("a"), track("b"), track("c")];
    let plays = vec![
        play("a", NOW - 50, true),
        play("a", NOW - 60, true),
        play("b", NOW - 10, true),
        play("b", NOW - 70, true),
        play("c", NOW - 10, true),
        play("c", NOW - 80, true),
    ];
    let stats = PlayStats::new(&plays, NOW);
    assert_eq!(ids(&on_repeat(&tracks, &stats)), ["b", "c", "a"]);
}

// --- rediscover -----------------------------------------------------------------

#[test]
fn rediscover_wants_often_played_and_quiet_for_sixty_days() {
    let edge = NOW - REDISCOVER_QUIET_DAYS * DAY_SECS;
    let long_ago = NOW - 200 * DAY_SECS;
    let tracks = vec![
        track("often-quiet"),
        track("often-just-quiet"),
        track("often-on-the-edge"),
        track("often-recent"),
        track("rare-quiet"),
        track("never"),
    ];
    let mut plays = Vec::new();
    for at in [long_ago, long_ago + 1, long_ago + 2] {
        plays.push(play("often-quiet", at, true));
    }
    for at in [long_ago, long_ago + 1, edge - 1] {
        plays.push(play("often-just-quiet", at, false));
    }
    // The last play exactly sixty days ago is still "in the last 60 days".
    for at in [long_ago, long_ago + 1, edge] {
        plays.push(play("often-on-the-edge", at, true));
    }
    for at in [long_ago, long_ago + 1, NOW - 5] {
        plays.push(play("often-recent", at, true));
    }
    for at in [long_ago, long_ago + 1] {
        plays.push(play("rare-quiet", at, true));
    }
    let stats = PlayStats::new(&plays, NOW);
    let found = ids(&rediscover(&tracks, &stats, NOW));
    // Same play count: the longer quiet first.
    assert_eq!(found, ["often-quiet", "often-just-quiet"]);
}

#[test]
fn rediscover_puts_the_most_played_first() {
    let tracks = vec![track("a"), track("b")];
    let old = NOW - 100 * DAY_SECS;
    let mut plays = vec![
        play("a", old, true),
        play("a", old, true),
        play("a", old, true),
    ];
    for _ in 0..5 {
        plays.push(play("b", old + 1_000, true));
    }
    let stats = PlayStats::new(&plays, NOW);
    assert_eq!(ids(&rediscover(&tracks, &stats, NOW)), ["b", "a"]);
}

// --- never played ---------------------------------------------------------------

#[test]
fn never_played_is_a_track_with_no_record_of_any_kind() {
    let tracks = vec![track("a"), track("b"), track("c"), track("d")];
    let plays = vec![
        // A skipped play still leaves its record when it reached 30 s: it was played.
        play("a", NOW - 1, false),
        // Another source's record of the same id says nothing about the local track.
        Play {
            track: TrackRef::tidal(2),
            at: NOW,
            completed: true,
        },
        play("b", NOW - 1, true),
    ];
    let stats = PlayStats::new(&plays, NOW);
    assert_eq!(ids(&never_played(&tracks, &stats)), ["c", "d"]);
}

// --- genres and decades ---------------------------------------------------------

#[test]
fn genres_group_by_the_normalised_name_and_need_enough_tracks() {
    let mut tracks = Vec::new();
    // 30 files spell it three ways; the commonest spelling names the shelf.
    tracks.extend(many("r", 20, |id| with_genres(id, &["Rock"])));
    tracks.extend(many("s", 8, |id| with_genres(id, &["rock"])));
    tracks.extend(many("t", 2, |id| with_genres(id, &["  ROCK "])));
    // 24 jazz tracks: one short of the minimum.
    tracks.extend(many("j", MIN_GROUP_TRACKS - 1, |id| {
        with_genres(id, &["Jazz"])
    }));
    // A track in two genres is in both, once; the same genre twice counts once.
    tracks.extend(many("m", 5, |id| {
        with_genres(id, &["Rock", "Jazz", "rock"])
    }));

    let found = genres(&tracks);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].key, "rock");
    assert_eq!(found[0].name, "Rock");
    assert_eq!(found[0].tracks.len(), 35);
    assert_eq!(found[1].key, "jazz");
    assert_eq!(found[1].tracks.len(), MIN_GROUP_TRACKS + 4);
}

#[test]
fn genres_are_the_largest_first_and_capped() {
    let mut tracks = Vec::new();
    for g in 0..(MAX_GENRE_SHELVES + 3) {
        let genre = format!("genre {g:02}");
        // Later genres are larger, so the three smallest are the ones cut.
        tracks.extend(many(&format!("g{g:02}-"), MIN_GROUP_TRACKS + g, |id| {
            with_genres(id, &[&genre])
        }));
    }
    let found = genres(&tracks);
    assert_eq!(found.len(), MAX_GENRE_SHELVES);
    assert_eq!(found[0].key, format!("genre {:02}", MAX_GENRE_SHELVES + 2));
    assert_eq!(found.last().unwrap().key, "genre 03");
}

#[test]
fn decades_come_from_the_year_and_ignore_junk() {
    let mut tracks = Vec::new();
    tracks.extend(many("a", 10, |id| from_year(id, Some(1990))));
    tracks.extend(many("b", 15, |id| from_year(id, Some(1999))));
    tracks.extend(many("c", MIN_GROUP_TRACKS, |id| from_year(id, Some(2003))));
    // One short, no year, and years that are not decades.
    tracks.extend(many("d", MIN_GROUP_TRACKS - 1, |id| {
        from_year(id, Some(1985))
    }));
    tracks.extend(many("e", 40, |id| from_year(id, None)));
    tracks.extend(many("f", 40, |id| from_year(id, Some(0))));
    tracks.extend(many("g", 40, |id| from_year(id, Some(9999))));

    let found = decades(&tracks);
    assert_eq!(
        found.iter().map(|(decade, _)| *decade).collect::<Vec<_>>(),
        [2000, 1990],
        "the newest first"
    );
    assert_eq!(found[1].1.len(), 25);
}

// --- the seed -------------------------------------------------------------------

#[test]
fn a_mix_keeps_its_order_for_the_day_and_changes_with_the_next() {
    let tracks = many("t", 60, |id| with_genres(id, &["Rock"]));
    fn candidates(tracks: &[MixTrack]) -> Vec<&MixTrack> {
        tracks.iter().collect()
    }

    let today = ids(&daily(candidates(&tracks), utc(NOW), "genre:rock"));
    let again = ids(&daily(candidates(&tracks), utc(NOW + 3_600), "genre:rock"));
    let tomorrow = ids(&daily(
        candidates(&tracks),
        utc(NOW + DAY_SECS),
        "genre:rock",
    ));
    let other_mix = ids(&daily(candidates(&tracks), utc(NOW), "genre:jazz"));
    assert_eq!(today, again, "the same day, the same order");
    assert_ne!(today, tomorrow, "tomorrow's differs");
    assert_ne!(today, other_mix, "and so does another mix's");
    // It is a reordering of the same tracks, whatever order they came in.
    let mut sorted = today.clone();
    sorted.sort();
    assert_eq!(sorted, ids(&candidates(&tracks)));
    let mut backwards = tracks.iter().collect::<Vec<_>>();
    backwards.reverse();
    assert_eq!(today, ids(&daily(backwards, utc(NOW), "genre:rock")));
}

#[test]
fn the_seed_and_the_rank_are_pinned() {
    // The same on every platform and run: a mix a user knows keeps its order across
    // versions. A change here is a deliberate one.
    assert_eq!(utc(0), 0);
    assert_eq!(utc(DAY_SECS - 1), 0);
    assert_eq!(utc(DAY_SECS), 1);
    assert_eq!(utc(-1), -1);
    assert_eq!(seed(20_000, "recent"), seed(20_000, "recent"));
    assert_ne!(seed(20_000, "recent"), seed(20_001, "recent"));
    assert_ne!(seed(20_000, "recent"), seed(20_000, "genre:rock"));
    assert_eq!(rank(1, "a"), rank(1, "a"));
    assert_ne!(rank(1, "a"), rank(2, "a"));
    assert_ne!(rank(1, "a"), rank(1, "b"));
}

/// Hours, for reading the day-boundary tests.
const HOUR: i64 = 3_600;

#[test]
fn the_day_starts_at_the_chosen_hour_on_the_local_clock() {
    // 2027-01-15 00:00 UTC.
    let midnight = 1_799_971_200;
    assert_eq!(midnight % DAY_SECS, 0);
    let today = utc(midnight);

    // The default: 04:00. At UTC+0, 03:59 is still yesterday and 04:00 is today.
    let at = |hour: i64, minute: i64| midnight + hour * HOUR + minute * 60;
    assert_eq!(DEFAULT_DAY_START_HOUR, 4);
    assert_eq!(day_of(at(3, 59), 0, DEFAULT_DAY_START_HOUR), today - 1);
    assert_eq!(day_of(at(4, 0), 0, DEFAULT_DAY_START_HOUR), today);
    assert_eq!(day_of(at(23, 59), 0, DEFAULT_DAY_START_HOUR), today);
    // The next day differs from 04:00 the next morning.
    assert_eq!(day_of(at(24 + 3, 59), 0, DEFAULT_DAY_START_HOUR), today);
    assert_eq!(day_of(at(24 + 4, 0), 0, DEFAULT_DAY_START_HOUR), today + 1);

    // The offset moves the boundary: at UTC+2, 04:00 local is 02:00 UTC.
    assert_eq!(day_of(at(1, 59), 2 * HOUR, 4), today - 1);
    assert_eq!(day_of(at(2, 0), 2 * HOUR, 4), today);
    // West of UTC: at UTC−5, 04:00 local is 09:00 UTC.
    assert_eq!(day_of(at(8, 59), -5 * HOUR, 4), today - 1);
    assert_eq!(day_of(at(9, 0), -5 * HOUR, 4), today);
    // Hour 0 is local midnight; hour 23 is 23:00; an hour past 23 is 23.
    assert_eq!(day_of(at(0, 0), 0, 0), today);
    assert_eq!(day_of(at(22, 59), 0, 23), today - 1);
    assert_eq!(day_of(at(23, 0), 0, 23), today);
    assert_eq!(day_of(at(23, 0), 0, 99), today);
}

#[test]
fn a_daylight_saving_change_neither_skips_nor_repeats_a_day() {
    // Central Europe, spring 2027: on 28 March at 01:00 UTC the clocks go from 02:00 CET
    // (UTC+1) to 03:00 CEST (UTC+2). The OS reports the offset in force at each instant.
    let change = 1_806_195_600_i64; // 2027-03-28 01:00:00 UTC
    let offset = |at: i64| if at < change { HOUR } else { 2 * HOUR };
    let day = |at: i64, hour: u32| day_of(at, offset(at), hour);
    // 2027-03-27 00:00 UTC.
    let saturday = change - 25 * HOUR;
    let before = day(saturday + 12 * HOUR, 4);

    // The change day starts at 04:00 CEST (02:00 UTC), on the wall clock.
    assert_eq!(day(change + HOUR - 1, 4), before, "03:59 CEST");
    assert_eq!(day(change + HOUR, 4), before + 1, "04:00 CEST");
    // And the next one at 04:00 CEST again, 24 hours later.
    assert_eq!(day(change + 25 * HOUR - 1, 4), before + 1);
    assert_eq!(day(change + 25 * HOUR, 4), before + 2);
    // Day by day through the change, every 15 minutes, the day only ever steps by one.
    let mut last = day(saturday, 4);
    for step in 0..(4 * 24 * 3) {
        let now = day(saturday + step * 15 * 60, 4);
        assert!(now == last || now == last + 1, "step {step}");
        last = now;
    }
    // A start hour inside the skipped hour (02:00) starts the day at 03:00 CEST.
    assert_eq!(day(change - 1, 2), before, "01:59 CET");
    assert_eq!(day(change, 2), before + 1, "03:00 CEST");

    // Autumn 2027: on 31 October at 01:00 UTC the clocks go from 03:00 CEST back to
    // 02:00 CET. With the day starting at 02:00, the repeated hour stays in the new day.
    let back = 1_824_944_400_i64; // 2027-10-31 01:00:00 UTC
    let offset = |at: i64| if at < back { 2 * HOUR } else { HOUR };
    let day = |at: i64| day_of(at, offset(at), 2);
    let sunday = day(back - HOUR + 1);
    assert_eq!(day(back - HOUR - 1), sunday - 1, "01:59 CEST");
    assert_eq!(day(back - HOUR), sunday, "02:00 CEST");
    assert_eq!(day(back), sunday, "02:00 CET, the repeated hour");
    assert_eq!(day(back + HOUR - 1), sunday, "02:59 CET");
}

#[test]
fn a_mix_longer_than_the_limit_is_a_daily_sample_of_it() {
    let tracks = many("t", 250, |id| with_genres(id, &["Rock"]));
    let all = tracks.iter().collect::<Vec<_>>();
    let today = ids(&daily(all.clone(), 1, "genre:rock"));
    let tomorrow = ids(&daily(all, 2, "genre:rock"));
    assert_eq!(today.len(), MIX_LENGTH);
    assert_eq!(tomorrow.len(), MIX_LENGTH);
    assert_ne!(today, tomorrow);
}

// --- the shelves ----------------------------------------------------------------

#[test]
fn compute_lists_the_shelves_in_order_and_leaves_out_the_ones_below_their_minimum() {
    let mut tracks = Vec::new();
    for n in 0..60 {
        let id = format!("t{n:03}");
        tracks.push(MixTrack {
            added_at: i64::from(n) * DAY_SECS,
            year: Some(if n < 30 { 1994 } else { 2011 }),
            genres: vec![if n < 40 { "Rock" } else { "Jazz" }.to_owned()],
            art: Some(format!("art{}", n % 7)),
            ..track(&id)
        });
    }
    // On repeat: twelve tracks played twice this month. Rediscover: ten played long ago.
    let mut plays = Vec::new();
    for n in 0..12 {
        let id = format!("t{n:03}");
        plays.push(play(&id, NOW - 100, true));
        plays.push(play(&id, NOW - 200, true));
    }
    for n in 20..30 {
        let id = format!("t{n:03}");
        for k in 0..3 {
            plays.push(play(&id, NOW - 90 * DAY_SECS + k, true));
        }
    }
    let shelves = compute(&tracks, &plays, NOW, utc(NOW));
    let listed: Vec<&str> = shelves.iter().map(|shelf| shelf.id.as_str()).collect();
    // Never played: 60 - 12 - 10 = 38. Jazz (20 tracks) and 2011 (30 tracks)...
    assert_eq!(
        listed,
        [
            "recent",
            "on_repeat",
            "rediscover",
            "never_played",
            "decade:2010",
            "decade:1990",
            "genre:rock",
        ]
    );
    let by_id = |id: &str| shelves.iter().find(|shelf| shelf.id == id).unwrap();
    assert_eq!(by_id("recent").tracks.len(), 60);
    assert_eq!(by_id("recent").tracks[0], "t059", "newest first");
    assert_eq!(by_id("on_repeat").tracks.len(), 12);
    assert_eq!(by_id("rediscover").tracks.len(), 10);
    assert_eq!(by_id("never_played").tracks.len(), 38);
    assert_eq!(by_id("decade:2010").parts.decade, Some(2010));
    assert_eq!(by_id("genre:rock").parts.genre.as_deref(), Some("Rock"));
    assert_eq!(by_id("genre:rock").kind, MixKind::Genre);
    assert_eq!(by_id("recent").covers.len(), COVER_COUNT);
    let mut distinct = by_id("recent").covers.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), COVER_COUNT, "the covers are distinct");

    // Today's order is today's, and a day later it is another.
    let again = compute(&tracks, &plays, NOW + 60, utc(NOW + 60));
    assert_eq!(again, shelves);
    let tomorrow = compute(&tracks, &plays, NOW + DAY_SECS, utc(NOW + DAY_SECS));
    assert_ne!(
        tomorrow
            .iter()
            .find(|s| s.id == "genre:rock")
            .unwrap()
            .tracks,
        by_id("genre:rock").tracks
    );
    assert_eq!(
        tomorrow.iter().find(|s| s.id == "recent").unwrap().tracks,
        by_id("recent").tracks,
        "recently added keeps its meaning in its order"
    );
}

#[test]
fn a_small_library_has_no_shelves() {
    let tracks = many("t", MIN_SHELF_TRACKS - 1, track);
    assert!(compute(&tracks, &[], NOW, utc(NOW)).is_empty());
    assert!(compute(&[], &[], NOW, utc(NOW)).is_empty());
    assert!(artist_shelves(&tracks, &[], NOW, utc(NOW)).is_empty());
    // Exactly the minimum earns Never played, and Recently added once a second day added some.
    let mut tracks = many("t", MIN_SHELF_TRACKS, track);
    tracks[0].added_at = 2 * DAY_SECS;
    let listed: Vec<String> = compute(&tracks, &[], NOW, utc(NOW))
        .into_iter()
        .map(|shelf| shelf.id)
        .collect();
    assert_eq!(listed, ["recent", "never_played"]);
}

// --- an artist's mix ------------------------------------------------------------

#[test]
fn the_artist_mix_puts_the_least_played_tracks_first() {
    let tracks = vec![
        by("a", "ann", "Ann"),
        by("b", "ann", "Ann"),
        by("c", "ann", "ANN"),
        by("d", "ann", "Ann"),
        by("other", "bob", "Bob"),
    ];
    let plays = vec![
        play("a", NOW - 1, true),
        play("a", NOW - 2, true),
        play("a", NOW - 3, true),
        play("b", NOW - 1, true),
        // Other artists' plays and TIDAL records change nothing.
        play("other", NOW - 1, true),
    ];
    let mix = artist_mix(&tracks, &plays, "ann", NOW, utc(NOW)).expect("four tracks is enough");
    assert_eq!(mix.id, "artist:ann");
    assert_eq!(mix.kind, MixKind::Artist);
    assert_eq!(mix.parts.artist, Some(("ann".to_owned(), "Ann".to_owned())));
    assert_eq!(mix.tracks.len(), 4);
    assert_eq!(
        &mix.tracks[2..],
        ["b", "a"],
        "b was played once, a three times"
    );
    let mut unplayed = mix.tracks[..2].to_vec();
    unplayed.sort();
    assert_eq!(unplayed, ["c", "d"], "the tie is the day's shuffle");

    let again = artist_mix(&tracks, &plays, "ann", NOW + 100, utc(NOW + 100)).unwrap();
    assert_eq!(again, mix);
}

#[test]
fn an_artist_with_few_tracks_has_no_mix() {
    let tracks = vec![by("a", "ann", "Ann"), by("b", "ann", "Ann")];
    assert!(artist_mix(&tracks, &[], "ann", NOW, utc(NOW)).is_none());
    assert!(artist_mix(&tracks, &[], "nobody", NOW, utc(NOW)).is_none());
}

// --- the plays of other sources -----------------------------------------------

fn song(id: &str, title: &str, artist: &str) -> MixTrack {
    MixTrack {
        title: Some(title.to_owned()),
        ..by(id, &format!("id-{artist}"), artist)
    }
}

fn streamed(title: &str, artist: &str, at: i64) -> OtherPlay {
    OtherPlay {
        title: title.to_owned(),
        artist: artist.to_owned(),
        at,
        completed: true,
    }
}

#[test]
fn a_streamed_song_counts_for_the_librarys_copy_of_it() {
    let tracks = [
        song("a", "Come As You Are", "Nirvana"),
        song(
            "b",
            "Don't Fear The Reaper (Remastered)",
            "Blue Öyster Cult",
        ),
        song("c", "Enter Sandman", "Metallica"),
    ];
    let matched = |title: &str, artist: &str| -> Vec<String> {
        matched_plays(&tracks, &[streamed(title, artist, 7)])
            .iter()
            .map(|play| play.track.id().to_owned())
            .collect()
    };
    assert_eq!(matched("Come as You Are", "Nirvana"), ["a"]);
    assert_eq!(matched("Come As You Are - 2021 Remaster", "Nirvana"), ["a"]);
    assert_eq!(
        matched("Enter Sandman (feat. Nobody) [Mono]", "Metallica"),
        ["c"]
    );
    // Other spellings of the artist, and the note on the file's side.
    assert_eq!(
        matched("(Don’t Fear) The Reaper", "The Blue Oyster Cult"),
        ["b"]
    );
    // Another recording, another artist, a song that is not here.
    let none = Vec::<String>::new();
    assert_eq!(matched("Come As You Are (Live)", "Nirvana"), none);
    assert_eq!(matched("Enter Sandman - Live Version", "Metallica"), none);
    assert_eq!(matched("Enter Sandman (Remix)", "Metallica"), none);
    assert_eq!(matched("Come As You Are", "Beyoncé"), none);
    assert_eq!(matched("Lithium", "Nirvana"), none);
    assert_eq!(matched("", ""), none);

    // A match is an ordinary play: twice in the month is On repeat, and it is not unplayed.
    let plays = matched_plays(
        &tracks,
        &[
            streamed("Come As You Are", "Nirvana", NOW - 50),
            streamed("Come As You Are", "Nirvana", NOW - 90),
        ],
    );
    let stats = PlayStats::new(&plays, NOW);
    assert_eq!(ids(&on_repeat(&tracks, &stats)), ["a"]);
    assert_eq!(ids(&never_played(&tracks, &stats)), ["b", "c"]);
}

#[test]
fn a_song_on_several_albums_counts_for_the_original() {
    let on = |id: &str, year: u32, compilation: bool| MixTrack {
        year: Some(year),
        compilation,
        ..song(id, "Dream On", "Aerosmith")
    };
    let hit = |tracks: &[MixTrack]| {
        matched_plays(tracks, &[streamed("Dream On", "Aerosmith", 1)])[0]
            .track
            .id()
            .to_owned()
    };
    assert_eq!(
        hit(&[on("late", 1993, false), on("first", 1973, false)]),
        "first"
    );
    assert_eq!(
        hit(&[on("hits", 1970, true), on("album", 1973, false)]),
        "album"
    );
}

// --- what the page asks of the rules ------------------------------------------

#[test]
fn recently_added_waits_for_music_added_after_the_first_scan() {
    let first = many("a", 30, |id| added(id, 1_000));
    let listed = |tracks: &[MixTrack]| {
        compute(tracks, &[], NOW, utc(NOW))
            .iter()
            .any(|shelf| shelf.kind == MixKind::Recent)
    };
    assert!(!listed(&first), "one scan brought everything");
    let mut slow = first.clone();
    slow.push(added("z", 1_000 + FIRST_SCAN_SECS));
    assert!(
        !listed(&slow),
        "the first scan of a big library takes hours"
    );
    slow.push(added("y", 1_001 + FIRST_SCAN_SECS));
    assert!(listed(&slow));
}

#[test]
fn a_genre_that_is_one_band_is_no_genre_mix() {
    let of = |prefix: &str, count: usize, artist: &str, genre: &str| {
        many(prefix, count, |id| MixTrack {
            genres: vec![genre.to_owned()],
            ..by(id, artist, artist)
        })
    };
    // Two artists only; then three with one on 61 of 100.
    let mut two = of("a", 30, "Kiss", "Glam");
    two.extend(of("b", 30, "Slade", "Glam"));
    assert!(genres(&two).is_empty());
    let mut lopsided = of("a", 61, "Kiss", "Glam");
    lopsided.extend(of("b", 20, "Slade", "Glam"));
    lopsided.extend(of("c", 19, "Sweet", "Glam"));
    assert!(genres(&lopsided).is_empty());
    lopsided.extend(of("d", 2, "Sweet", "Glam"));
    assert_eq!(genres(&lopsided).len(), 1);
}

#[test]
fn a_value_with_several_genres_and_a_genre_spelled_two_ways_are_read_as_the_genres_they_are() {
    let mut tracks = many("a", 15, |id| with_genres(id, &["Pop, Rock, Metal"]));
    tracks.extend(many("b", 15, |id| with_genres(id, &["Heavy-Metal/metal"])));
    tracks.extend(many("c", 20, |id| with_genres(id, &["Heavy Metal"])));
    let found = genres(&tracks);
    let listed: Vec<(&str, usize)> = found
        .iter()
        .map(|group| (group.name.as_str(), group.tracks.len()))
        .collect();
    assert_eq!(listed, [("Heavy Metal", 35), ("Metal", 30)]);
}

#[test]
fn a_decade_leaves_out_what_is_marked_as_a_compilation() {
    let mut tracks = many("a", MIN_GROUP_TRACKS, |id| from_year(id, Some(2021)));
    assert_eq!(decades(&tracks).len(), 1);
    tracks[0].compilation = true;
    assert!(decades(&tracks).is_empty());
}

#[test]
fn a_mix_names_the_artists_most_of_it_is_by() {
    let mut tracks = many("a", 5, |id| by(id, "x", "The Kinks"));
    tracks.extend(many("b", 4, |id| by(id, "y", "Kinks")));
    tracks.extend(many("c", 6, |id| by(id, "z", "Free")));
    tracks.extend(many("d", 3, |id| by(id, "w", "Bad Company")));
    tracks.extend(many("e", 2, |id| by(id, "v", "Slade")));
    let never = compute(&tracks, &[], NOW, utc(NOW));
    assert_eq!(never[0].id, "never_played");
    assert_eq!(never[0].artists.len(), NAMED_ARTISTS);
    // Nine by the Kinks however they are spelled, then Free, then Bad Company.
    assert_eq!(never[0].artists[0], "The Kinks", "as most files spell it");
    assert_eq!(never[0].artists[1..], ["Free", "Bad Company"]);
}

#[test]
fn the_artist_mixes_are_of_the_artists_played_most_each_once() {
    let album = |prefix: &str, count: usize, id: &str, name: &str| {
        many(prefix, count, |track| MixTrack {
            album_artist: Some(name.to_owned()),
            art: Some(format!("art-{prefix}")),
            ..by(track, id, name)
        })
    };
    let mut tracks = album("a", 4, "boc", "Blue Öyster Cult");
    // Another spelling of the same band, a band with two tracks, and nobody's album.
    tracks.extend(album("b", 3, "the-boc", "The Blue Öyster Cult"));
    tracks.extend(album("c", 2, "two", "Two Songs"));
    tracks.extend(album("d", 9, "va", "Various Artists"));
    tracks.extend(album("e", 5, "kansas", "Kansas"));
    tracks.extend(album("f", 6, "slade", "Slade"));
    // Kansas on a soundtrack: the cover is still one of their own.
    tracks.push(MixTrack {
        album_artist: Some("Various Artists".to_owned()),
        art: Some("art-soundtrack".to_owned()),
        ..by("s1", "kansas", "Kansas")
    });
    let plays = [
        play("e000", NOW - 10, true),
        play("e001", NOW - 20, false),
        play("a000", NOW - 30, true),
    ];
    let shelves = artist_shelves(&tracks, &plays, NOW, utc(NOW));
    let listed: Vec<&str> = shelves.iter().map(|shelf| shelf.id.as_str()).collect();
    assert_eq!(listed, ["artist:kansas", "artist:boc", "artist:slade"]);
    assert_eq!(shelves[0].covers[0], "art-e");
    assert_eq!(shelves[0].tracks.len(), 6);
}
