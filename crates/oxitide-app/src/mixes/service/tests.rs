//! The service over a fake host: the debounce, which passes re-read the index, the
//! day roll and the pause. No database, no clock.

use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, AtomicUsize};

use oxitide_core::TrackRef;

use super::*;
use crate::mixes::features::tests::features;

const NOW: i64 = 1_800_000_000;

struct Fake {
    now: AtomicI64,
    offset: AtomicI64,
    hour: AtomicU32,
    tracks: Mutex<Vec<MixTrack>>,
    plays: Mutex<Vec<Play>>,
    others: Mutex<Vec<rules::OtherPlay>>,
    /// The tracks (of `tracks`, by position) that have an analysis.
    analysed: AtomicUsize,
    /// What `analysed_count` answers; `u64::MAX` = the number in `analysed`.
    count: AtomicU64,
    reads: AtomicUsize,
    analysis_reads: AtomicUsize,
    play_reads: AtomicUsize,
    changes: AtomicUsize,
    /// Set while `library` runs, so a test can hold a pass in flight.
    gate: Mutex<()>,
}

impl Fake {
    fn new(count: usize) -> Arc<Self> {
        Arc::new(Self {
            now: AtomicI64::new(NOW),
            offset: AtomicI64::new(0),
            hour: AtomicU32::new(0),
            tracks: Mutex::new(tracks(count)),
            plays: Mutex::new(Vec::new()),
            others: Mutex::new(Vec::new()),
            analysed: AtomicUsize::new(0),
            count: AtomicU64::new(u64::MAX),
            reads: AtomicUsize::new(0),
            analysis_reads: AtomicUsize::new(0),
            play_reads: AtomicUsize::new(0),
            changes: AtomicUsize::new(0),
            gate: Mutex::new(()),
        })
    }
}

fn tracks(count: usize) -> Vec<MixTrack> {
    (0..count)
        .map(|n| MixTrack {
            track: format!("t{n:03}"),
            title: Some(format!("Song {n}")),
            added_at: i64::try_from(n).unwrap() * rules::DAY_SECS,
            album: None,
            album_artist: None,
            compilation: false,
            disc_number: None,
            track_number: None,
            year: None,
            genres: vec!["Rock".to_owned()],
            artists: vec![oxitide_local::mixes::MixArtist {
                id: format!("a{}", n % 4),
                name: format!("Artist {}", n % 4),
            }],
            art: None,
        })
        .collect()
}

impl MixHost for Fake {
    fn library(&self) -> Result<Option<Vec<MixTrack>>, String> {
        let _held = self.gate.lock().unwrap();
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(self.tracks.lock().unwrap().clone()))
    }

    fn analyses(&self) -> Result<Option<Analyses>, String> {
        self.analysis_reads.fetch_add(1, Ordering::SeqCst);
        let analysed = self.analysed.load(Ordering::SeqCst);
        let features: Vec<(String, MixFeatures)> = self
            .tracks
            .lock()
            .unwrap()
            .iter()
            .take(analysed)
            .enumerate()
            .map(|(n, track)| {
                let x = n as f64 / analysed.max(1) as f64;
                (
                    track.track.clone(),
                    features(Some(80.0 + 80.0 * x), -35.0 + 30.0 * x, 2_000.0),
                )
            })
            .collect();
        Ok(Some((features.len() as u64, features)))
    }

    fn analysed_count(&self) -> Option<u64> {
        match self.count.load(Ordering::SeqCst) {
            u64::MAX => Some(self.analysed.load(Ordering::SeqCst) as u64),
            count => Some(count),
        }
    }

    fn is_analysed(&self, track: &str) -> bool {
        let analysed = self.analysed.load(Ordering::SeqCst);
        self.tracks
            .lock()
            .unwrap()
            .iter()
            .take(analysed)
            .any(|row| row.track == track)
    }

    fn analysis_on(&self) -> bool {
        true
    }

    fn plays(&self) -> Vec<Play> {
        self.play_reads.fetch_add(1, Ordering::SeqCst);
        self.plays.lock().unwrap().clone()
    }

    fn other_plays(&self) -> Vec<rules::OtherPlay> {
        self.others.lock().unwrap().clone()
    }

    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    fn utc_offset(&self, _now: i64) -> i64 {
        self.offset.load(Ordering::SeqCst)
    }

    fn day_start_hour(&self) -> u32 {
        self.hour.load(Ordering::SeqCst)
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }
}

fn timing() -> Timing {
    Timing {
        quiet: Duration::from_millis(40),
        longest: Duration::from_millis(400),
    }
}

fn wait_for(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "the condition never held");
        thread::sleep(Duration::from_millis(10));
    }
}

fn ids(snapshot: &MixSnapshot, id: &str) -> Vec<String> {
    snapshot.mix(id, true).expect("the mix").shelf.tracks
}

#[test]
fn the_first_read_computes_on_demand_and_later_reads_use_the_cache() {
    let host = Fake::new(40);
    let service = MixService::start(host.clone(), timing()).unwrap();
    assert!(service.cached().is_none());
    let first = service.current(Duration::from_secs(5)).expect("a pass");
    let listed: Vec<&str> = first.shelves().iter().map(|s| s.id.as_str()).collect();
    assert_eq!(listed, ["recent", "never_played", "genre:rock"]);
    let again = service.current(Duration::from_secs(5)).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_burst_of_notes_is_one_pass_and_a_play_does_not_read_the_index_again() {
    let host = Fake::new(40);
    let service = MixService::start(host.clone(), timing()).unwrap();
    service.current(Duration::from_secs(5)).unwrap();
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
    let plays_before = host.play_reads.load(Ordering::SeqCst);

    // A finished play: the history is read again, the index is not.
    host.plays.lock().unwrap().push(Play {
        track: TrackRef::new("local", "t001").unwrap(),
        at: NOW - 5,
        completed: true,
    });
    for _ in 0..20 {
        service.note_plays();
    }
    wait_for(|| host.play_reads.load(Ordering::SeqCst) > plays_before);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        host.play_reads.load(Ordering::SeqCst),
        plays_before + 1,
        "one pass"
    );
    assert_eq!(
        host.reads.load(Ordering::SeqCst),
        1,
        "the rows were not re-read"
    );
    let cached = service.cached().unwrap();
    assert!(!ids(&cached, "never_played").contains(&"t001".to_owned()));

    // A scan that changed the index re-reads it, once for a burst.
    host.tracks
        .lock()
        .unwrap()
        .extend(tracks(60).into_iter().skip(40));
    service.note_scan(true);
    service.note_scan(true);
    service.note_index();
    wait_for(|| host.reads.load(Ordering::SeqCst) == 2);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.reads.load(Ordering::SeqCst), 2);
    assert_eq!(service.cached().unwrap().shelves()[0].tracks.len(), 60);
    assert!(host.changes.load(Ordering::SeqCst) >= 2, "the UI is told");
}

#[test]
fn a_scan_that_changed_nothing_notes_only_the_first_time() {
    let host = Fake::new(20);
    let service = MixService::start(host.clone(), timing()).unwrap();
    service.note_scan(false);
    wait_for(|| host.reads.load(Ordering::SeqCst) == 1);
    service.note_scan(false);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_new_day_reshuffles_the_cached_rows_without_reading_the_index() {
    let host = Fake::new(60);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let today = service.current(Duration::from_secs(5)).unwrap();
    let before = ids(&today, "genre:rock");
    assert_eq!(
        ids(
            &service.current(Duration::from_secs(5)).unwrap(),
            "genre:rock"
        ),
        before,
        "the same day, the same order"
    );

    host.now.store(NOW + rules::DAY_SECS, Ordering::SeqCst);
    let tomorrow = service.current(Duration::from_secs(5)).unwrap();
    assert_ne!(ids(&tomorrow, "genre:rock"), before);
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
    assert_eq!(tomorrow.day(), today.day() + 1);
}

#[test]
fn pausing_waits_for_a_pass_in_flight_and_stops_the_next() {
    let host = Fake::new(20);
    let service = MixService::start(host.clone(), timing()).unwrap();
    // Hold the pass inside `library`.
    let held = host.gate.lock().unwrap();
    service.note_index();
    wait_for(|| lock(&service.shared.state).computing);
    assert!(
        !service.pause(Duration::from_millis(50)),
        "a pass is running"
    );
    drop(held);
    assert!(service.pause(Duration::from_secs(5)), "it ended");

    let reads = host.reads.load(Ordering::SeqCst);
    service.note_index();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.reads.load(Ordering::SeqCst), reads, "paused: no pass");
    service.resume();
    wait_for(|| host.reads.load(Ordering::SeqCst) > reads);
}

#[test]
fn clearing_answers_with_no_shelves_and_tells_the_ui() {
    let host = Fake::new(40);
    let service = MixService::start(host.clone(), timing()).unwrap();
    assert!(!service
        .current(Duration::from_secs(5))
        .unwrap()
        .shelves()
        .is_empty());
    // The pass announces after it publishes, outside the lock: wait for that first.
    wait_for(|| host.changes.load(Ordering::SeqCst) == 1);
    let changes = host.changes.load(Ordering::SeqCst);
    service.clear();
    assert!(service
        .current(Duration::from_secs(5))
        .unwrap()
        .shelves()
        .is_empty());
    assert_eq!(host.changes.load(Ordering::SeqCst), changes + 1);
}

/// A pass in flight when the library is cleared does not put its shelves back.
#[test]
fn a_pass_in_flight_during_a_clear_is_dropped() {
    let host = Fake::new(40);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let held = host.gate.lock().unwrap();
    service.note_index();
    wait_for(|| lock(&service.shared.state).computing);
    service.clear();
    drop(held);
    wait_for(|| !lock(&service.shared.state).computing);
    assert!(service.cached().unwrap().shelves().is_empty());
    assert!(service
        .current(Duration::from_secs(5))
        .unwrap()
        .shelves()
        .is_empty());
}

#[test]
fn the_sound_shelves_recompute_as_the_library_is_analysed() {
    let host = Fake::new(200);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let wait = Duration::from_secs(5);
    let sound_reads = || host.analysis_reads.load(Ordering::SeqCst);
    let analysed = |count: usize| host.analysed.store(count, Ordering::SeqCst);

    let (first, count) = service.sound(wait).unwrap();
    assert_eq!((count, first.sound().rows), (0, 0));
    assert!(first.sound_shelves().is_empty());
    assert_eq!(sound_reads(), 1, "the first pass reads the analyses");

    // Below the step: the cached pass answers, with the count as it is now.
    analysed(24);
    let (snapshot, count) = service.sound(wait).unwrap();
    assert_eq!(count, 24);
    assert_eq!(snapshot.sound().rows, 0);
    assert_eq!(sound_reads(), 1, "a cache hit");

    // Past it: one pass that re-reads the analyses (not the index), and its answer.
    analysed(25);
    let (snapshot, count) = service.sound(wait).unwrap();
    assert_eq!((count, snapshot.sound().rows), (25, 25));
    assert_eq!(sound_reads(), 2);
    assert_eq!(
        host.reads.load(Ordering::SeqCst),
        1,
        "the rows were not re-read"
    );

    analysed(40);
    service.sound(wait).unwrap();
    assert_eq!(sound_reads(), 2, "15 more is below the step");
    analysed(99);
    let (snapshot, _) = service.sound(wait).unwrap();
    assert_eq!(snapshot.sound().rows, 99);
    assert!(
        snapshot.sound_shelves().is_empty(),
        "99 is under the minimum"
    );
    assert_eq!(sound_reads(), 3);

    // Crossing the minimum recomputes, whatever the step: the shelves appear.
    analysed(100);
    let (snapshot, count) = service.sound(wait).unwrap();
    assert_eq!(count, 100);
    assert_eq!(sound_reads(), 4);
    let ids: Vec<&str> = snapshot
        .sound_shelves()
        .iter()
        .map(|shelf| shelf.id.as_str())
        .collect();
    assert_eq!(ids, ["flow:calm", "flow:steady", "flow:lively"]);
    wait_for(|| host.changes.load(Ordering::SeqCst) >= 2);

    analysed(101);
    service.sound(wait).unwrap();
    assert_eq!(sound_reads(), 4);

    // A scan re-reads the analyses with the rows; a play reads neither.
    let play_reads = host.play_reads.load(Ordering::SeqCst);
    service.note_plays();
    wait_for(|| host.play_reads.load(Ordering::SeqCst) > play_reads);
    assert_eq!(sound_reads(), 4);
    service.note_index();
    wait_for(|| sound_reads() == 5);
    assert_eq!(host.reads.load(Ordering::SeqCst), 2);

    // A flow mix and a similar mix are asked by id like the rule shelves.
    let (calm, _) = service.mix("flow:calm", wait).unwrap();
    assert!(calm.shelf.tracks.len() >= sound::MIN_BAND_TRACKS);
    let (similar, _) = service.mix("similar:t050", wait).unwrap();
    assert_eq!(similar.shelf.tracks[0], "t050");
    assert_eq!(similar.reason, None);
    let (later, _) = service.mix("similar:t150", wait).unwrap();
    assert_eq!(later.reason, Some(EmptyReason::SeedNotAnalysed));
    assert!(service.mix("similar:nope", wait).is_none());
}

#[test]
fn an_empty_similar_mix_reads_the_analyses_again_only_when_they_could_fill_it() {
    let host = Fake::new(200);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let wait = Duration::from_secs(5);
    let sound_reads = || host.analysis_reads.load(Ordering::SeqCst);
    let analysed = |count: usize| host.analysed.store(count, Ordering::SeqCst);
    let reason = |id: &str| service.mix(id, wait).expect("the mix").0.reason;

    analysed(60);
    assert_eq!(reason("similar:t150"), Some(EmptyReason::SeedNotAnalysed));
    assert_eq!(sound_reads(), 1, "the first pass");

    // Other tracks were analysed, not the seed: nothing to read again for.
    analysed(140);
    assert_eq!(reason("similar:t150"), Some(EmptyReason::SeedNotAnalysed));
    assert_eq!(sound_reads(), 1);

    // The seed too: read again, and the mix is made from what is there now.
    analysed(151);
    assert_eq!(reason("similar:t150"), None);
    assert_eq!(sound_reads(), 2);
    // A mix with tracks is answered from the pass, however far the count moves.
    analysed(160);
    assert_eq!(reason("similar:t150"), None);
    assert_eq!(sound_reads(), 2);

    // Too few neighbours: read again when the count moved, not while it stands.
    analysed(5);
    service.note_index();
    wait_for(|| service.cached().unwrap().sound().rows == 5);
    let reads = sound_reads();
    assert_eq!(reason("similar:t000"), Some(EmptyReason::TooFew));
    assert_eq!(sound_reads(), reads);
    analysed(60);
    assert_eq!(reason("similar:t000"), None);
    assert_eq!(sound_reads(), reads + 1);
    // Only a similar mix does this: an unknown artist's mix stays what it was.
    analysed(70);
    assert!(service.mix("artist:nobody", wait).is_none());
    assert_eq!(sound_reads(), reads + 1);
}

#[test]
fn the_day_starts_at_the_hosts_hour_and_offset() {
    let host = Fake::new(60);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let wait = Duration::from_secs(5);
    // NOW is 08:00 UTC: with the day starting at 00:00 UTC it is day D.
    let today = service.current(wait).unwrap();
    let day = today.day();
    assert_eq!(day, rules::day_of(NOW, 0, 0));

    // Starting at 09:00, 08:00 is still the day before: the same rows, its shuffle.
    host.hour.store(9, Ordering::SeqCst);
    let earlier = service.current(wait).unwrap();
    assert_eq!(earlier.day(), day - 1);
    assert_ne!(ids(&earlier, "genre:rock"), ids(&today, "genre:rock"));
    // At UTC+2 it is 10:00 local: today again.
    host.offset.store(2 * 3_600, Ordering::SeqCst);
    assert_eq!(service.current(wait).unwrap().day(), day);
    assert_eq!(
        host.reads.load(Ordering::SeqCst),
        1,
        "never re-read for a day"
    );

    // Changing the hour tells the UI even when the day stays the same.
    wait_for(|| host.changes.load(Ordering::SeqCst) >= 1);
    thread::sleep(Duration::from_millis(100));
    let changes = host.changes.load(Ordering::SeqCst);
    service.note_day();
    wait_for(|| host.changes.load(Ordering::SeqCst) == changes + 1);
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn an_artist_mix_is_made_on_demand_from_the_cached_rows() {
    let host = Fake::new(10);
    {
        let mut rows = host.tracks.lock().unwrap();
        for row in rows.iter_mut().take(4) {
            row.artists.push(oxitide_local::mixes::MixArtist {
                id: "ann".to_owned(),
                name: "Ann".to_owned(),
            });
        }
    }
    let service = MixService::start(host.clone(), timing()).unwrap();
    let (mix, _) = service
        .mix("artist:ann", Duration::from_secs(5))
        .expect("a mix");
    assert_eq!(mix.shelf.tracks.len(), 4);
    assert_eq!(mix.reason, None);
    assert!(service
        .mix("artist:nobody", Duration::from_secs(5))
        .is_none());
    assert!(service
        .mix("genre:nothing", Duration::from_secs(5))
        .is_none());
}

#[test]
fn a_streamed_song_moves_the_librarys_copy_and_the_artist_mixes_are_listed_apart() {
    let host = Fake::new(40);
    let service = MixService::start(host.clone(), timing()).unwrap();
    let first = service.current(Duration::from_secs(5)).unwrap();
    assert_eq!(ids(&first, "never_played").len(), 40);
    let artists: Vec<&str> = first
        .artist_shelves()
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        artists,
        ["artist:a0", "artist:a1", "artist:a2", "artist:a3"]
    );

    host.others.lock().unwrap().push(rules::OtherPlay {
        title: "song 7".to_owned(),
        artist: "Artist 3".to_owned(),
        at: NOW - 60,
        completed: true,
    });
    service.note_plays();
    wait_for(|| {
        service
            .cached()
            .is_some_and(|now| ids(&now, "never_played").len() == 39)
    });
    let now = service.cached().unwrap();
    assert!(!ids(&now, "never_played").contains(&"t007".to_owned()));
    assert_eq!(now.artist_shelves()[0].id, "artist:a3", "played most");
    assert_eq!(
        host.reads.load(Ordering::SeqCst),
        1,
        "the index is not read again"
    );
}
