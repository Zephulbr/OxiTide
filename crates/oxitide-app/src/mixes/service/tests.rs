//! The service over a fake host: the debounce, which passes re-read the index, the
//! day roll and the pause. No database, no clock.

use std::sync::atomic::{AtomicI64, AtomicUsize};

use oxitide_core::TrackRef;

use super::*;

const NOW: i64 = 1_800_000_000;

struct Fake {
    now: AtomicI64,
    tracks: Mutex<Vec<MixTrack>>,
    plays: Mutex<Vec<Play>>,
    reads: AtomicUsize,
    play_reads: AtomicUsize,
    changes: AtomicUsize,
    /// Set while `library` runs, so a test can hold a pass in flight.
    gate: Mutex<()>,
}

impl Fake {
    fn new(count: usize) -> Arc<Self> {
        Arc::new(Self {
            now: AtomicI64::new(NOW),
            tracks: Mutex::new(tracks(count)),
            plays: Mutex::new(Vec::new()),
            reads: AtomicUsize::new(0),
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
            added_at: i64::try_from(n).unwrap(),
            album: None,
            disc_number: None,
            track_number: None,
            year: None,
            genres: vec!["Rock".to_owned()],
            artists: Vec::new(),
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

    fn plays(&self) -> Vec<Play> {
        self.play_reads.fetch_add(1, Ordering::SeqCst);
        self.plays.lock().unwrap().clone()
    }

    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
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
    snapshot.mix(id).expect("the mix").tracks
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
    let mix = service
        .mix("artist:ann", Duration::from_secs(5))
        .expect("a mix");
    assert_eq!(mix.tracks.len(), 4);
    assert!(service
        .mix("artist:nobody", Duration::from_secs(5))
        .is_none());
    assert!(service
        .mix("genre:nothing", Duration::from_secs(5))
        .is_none());
}
