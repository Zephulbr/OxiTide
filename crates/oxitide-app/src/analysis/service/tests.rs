//! The job and the helper on real files in a temp library (WAVs written at test time).

use std::path::Path;
use std::time::{Duration, Instant};

use oxitide_audio::analysis::MeasureSource;
use oxitide_local::analysis::{counts, stored};

use super::super::testing::{quick, tone, wait_until, write_wav, FileWriter, Library, TestHost};
use super::*;

const LONG: Duration = Duration::from_secs(60);

fn wav(seconds: f64, hz: f64) -> impl Fn(&Path) {
    move |path: &Path| write_wav(path, 8_000, 1, &tone(8_000, 1, seconds, hz))
}

fn start(library: &Library, host: &Arc<TestHost>) {
    library
        .source
        .attach_analysis(host.clone(), quick())
        .unwrap();
}

fn service(library: &Library) -> &AnalysisService {
    library.source.analysis().expect("attached")
}

fn status_is(host: &TestHost, check: impl Fn(&AnalysisStatus) -> bool) -> bool {
    host.last().is_some_and(|status| check(&status))
}

#[test]
fn the_job_analyses_every_track_stores_it_and_reports_it_done() {
    let (a, b, c) = (wav(4.0, 220.0), wav(4.0, 330.0), wav(4.0, 440.0));
    let library = Library::new("all", &[("a.wav", &a), ("b.wav", &b), ("c.wav", &c)]);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "three analysed", || {
        status_is(&host, |s| s.analysed == 3 && s.total == 3 && !s.running)
    });
    let index = library.index();
    let ids: Vec<String> = ["a.wav", "b.wav", "c.wav"]
        .iter()
        .map(|name| library.track(name).id().to_owned())
        .collect();
    let rows = stored(&index, VERSION, &ids).unwrap();
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert!(
            oxitide_audio::analysis::TrackAnalysis::from_json(&row.features).is_some(),
            "a stored row reads back"
        );
    }
    assert_eq!(counts(&index, VERSION).unwrap().analysed, 3);
    assert_eq!(
        service(&library).status().paused_reason,
        None,
        "done, not paused"
    );
}

/// A finished library stays "done" whatever plays: no `Drive`, `Playback` or `Transition`
/// state, and no event per track, until the index changes.
#[test]
fn a_finished_library_says_done_while_local_tracks_play_and_sends_nothing_more() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("done", &[("a.wav", &a), ("b.wav", &b)]);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "both analysed and reported done", || {
        status_is(&host, |s| {
            s.analysed == 2 && !s.running && s.paused_reason.is_none()
        })
    });
    let sent = host.statuses.lock().unwrap().len();

    // A local file plays from the library's drive, just started, near the end with AutoMix.
    let playing = library.track("a.wav");
    host.set(|inputs| {
        inputs.automix = true;
        inputs.seen = Seen {
            playing: true,
            since_start: Some(Duration::from_secs(1)),
            remaining_ms: Some(5_000),
            current: Some(playing.clone()),
            window: Arc::default(),
        };
    });
    for _ in 0..6 {
        service(&library).wake();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(service(&library).status().paused_reason, None, "still done");
    assert_eq!(
        host.statuses.lock().unwrap().len(),
        sent,
        "no event per playback change"
    );

    // Off is still said.
    host.set(|inputs| inputs.enabled = false);
    service(&library).wake();
    wait_until(LONG, "off", || {
        service(&library).status().paused_reason == Some(PauseReason::Off)
    });
}

#[test]
fn a_track_too_short_to_analyse_is_recorded_once_and_counted_as_failed() {
    let (short, long) = (wav(1.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("short", &[("short.wav", &short), ("long.wav", &long)]);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "one analysed, one failed", || {
        status_is(&host, |s| s.analysed == 1 && s.failed == 1 && s.total == 2)
    });
    // Not retried: the job goes idle, its inputs read a few more times, nothing changes.
    let reads = host.reads.load(Ordering::SeqCst);
    wait_until(LONG, "the job to look again", || {
        host.reads.load(Ordering::SeqCst) > reads + 4
    });
    let status = service(&library).status();
    assert_eq!((status.analysed, status.failed), (1, 1));
    assert!(!status.running);
}

#[test]
fn the_job_waits_on_battery_and_resumes_on_mains() {
    let a = wav(4.0, 220.0);
    let library = Library::new("battery", &[("a.wav", &a)]);
    let host = TestHost::new(&library.source);
    host.set(|inputs| inputs.on_battery = true);
    start(&library, &host);
    wait_until(LONG, "the battery pause", || {
        service(&library).status().paused_reason == Some(PauseReason::Battery)
    });
    // It really waits: a second later nothing is analysed.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(counts(&library.index(), VERSION).unwrap().analysed, 0);

    host.set(|inputs| inputs.on_battery = false);
    service(&library).wake();
    wait_until(LONG, "the analysis after the pause", || {
        status_is(&host, |s| s.analysed == 1)
    });
}

#[test]
fn turning_it_off_abandons_the_file_in_flight_and_a_stop_ends_within_a_second() {
    // Long enough that the test sees it running (8 kHz mono decodes fast).
    let long = wav(900.0, 220.0);
    let library = Library::new("cancel", &[("long.wav", &long)]);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "the analysis to start", || {
        service(&library).status().running
    });

    host.set(|inputs| inputs.enabled = false);
    let turned_off = Instant::now();
    service(&library).wake();
    wait_until(Duration::from_secs(5), "the job to stop analysing", || {
        let status = service(&library).status();
        !status.running && status.paused_reason == Some(PauseReason::Off)
    });
    assert!(
        turned_off.elapsed() < Duration::from_secs(2),
        "{:?}",
        turned_off.elapsed()
    );
    let index = library.index();
    let done = counts(&index, VERSION).unwrap();
    assert_eq!(
        (done.analysed, done.failed),
        (0, 0),
        "an abandoned file records nothing"
    );

    // On again, then a stop while it runs: both threads end within the bound.
    host.set(|inputs| inputs.enabled = true);
    service(&library).wake();
    wait_until(LONG, "the analysis to start again", || {
        service(&library).status().running
    });
    let stopping = Instant::now();
    assert!(
        service(&library).stop(Duration::from_secs(1)),
        "stopped in time"
    );
    assert!(stopping.elapsed() < Duration::from_secs(1));
    assert_eq!(counts(&index, VERSION).unwrap().analysed, 0);
}

#[test]
fn while_a_local_file_plays_its_drive_waits_and_comes_back_afterwards() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("drive", &[("a.wav", &a), ("b.wav", &b)]);
    let playing = library.track("a.wav");
    let host = TestHost::new(&library.source);
    host.set(|inputs| {
        inputs.seen = Seen {
            playing: true,
            since_start: Some(Duration::from_secs(60)),
            remaining_ms: Some(120_000),
            current: Some(playing.clone()),
            window: Arc::default(),
        };
    });
    start(&library, &host);
    wait_until(LONG, "the drive wait", || {
        service(&library).status().paused_reason == Some(PauseReason::Drive)
    });
    assert_eq!(counts(&library.index(), VERSION).unwrap().analysed, 0);

    host.set(|inputs| inputs.seen.playing = false);
    service(&library).wake();
    wait_until(LONG, "both analysed once playback stopped", || {
        status_is(&host, |s| s.analysed == 2)
    });
}

#[test]
fn a_drive_that_is_away_is_skipped_not_failed_and_tried_again_later() {
    let a = wav(4.0, 220.0);
    let library = Library::new("away", &[("a.wav", &a)]);
    library.unplug();
    let host = TestHost::new(&library.source);
    library
        .source
        .attach_analysis(
            host.clone(),
            Timing {
                defer: Duration::from_millis(500),
                ..quick()
            },
        )
        .unwrap();
    // The job looks a few times and finds the file's drive away each time.
    let reads = host.reads.load(Ordering::SeqCst);
    wait_until(LONG, "the job to look", || {
        host.reads.load(Ordering::SeqCst) > reads + 6
    });
    let index = library.index();
    let done = counts(&index, VERSION).unwrap();
    assert_eq!(
        (done.analysed, done.failed),
        (0, 0),
        "away is not a failure"
    );

    library.plug();
    wait_until(LONG, "the analysis once the drive is back", || {
        status_is(&host, |s| s.analysed == 1 && s.failed == 0)
    });
}

#[test]
fn the_cache_loads_the_window_and_follows_a_store_inside_it() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("cache", &[("a.wav", &a), ("b.wav", &b)]);
    let (first, second) = (library.track("a.wav"), library.track("b.wav"));
    let cache = library.source.measure_cache();
    // Wanted before anything is analysed: nothing to load yet.
    cache.want(Arc::new(vec![
        first.id().to_owned(),
        second.id().to_owned(),
    ]));
    let host = TestHost::new(&library.source);
    start(&library, &host);
    // Each store inside the window reloads the cache.
    wait_until(LONG, "both loaded", || {
        cache.measures(&first).is_some() && cache.measures(&second).is_some()
    });
    // Out of the window, out of the cache.
    cache.want(Arc::new(vec![second.id().to_owned()]));
    service(&library).wake();
    wait_until(LONG, "the window to shrink", || {
        cache.measures(&first).is_none()
    });
    assert!(cache.measures(&second).is_some());
}

#[test]
fn a_pause_lets_go_of_the_index_and_resume_carries_on() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("pause", &[("a.wav", &a), ("b.wav", &b)]);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    let analysis = service(&library);
    assert!(
        analysis.pause(Duration::from_secs(5)),
        "both threads let go"
    );
    let before = counts(&library.index(), VERSION).unwrap().analysed;
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        counts(&library.index(), VERSION).unwrap().analysed,
        before,
        "paused: nothing is stored"
    );
    analysis.resume();
    wait_until(LONG, "both analysed after the resume", || {
        status_is(&host, |s| s.analysed == 2)
    });
    // The removal's clear: no stored measures are answered any more.
    analysis.clear();
    assert!(library
        .source
        .measure_cache()
        .measures(&library.track("a.wav"))
        .is_none());
}

#[test]
fn the_status_event_is_throttled_and_its_last_change_is_never_held_back() {
    type Boxed = Box<dyn Fn(&Path)>;
    let names: Vec<String> = (0..6).map(|i| format!("t{i}.wav")).collect();
    let writers: Vec<Boxed> = (0..6)
        .map(|i| Box::new(wav(3.5, 200.0 + 50.0 * f64::from(i))) as Boxed)
        .collect();
    let refs: Vec<FileWriter<'_>> = names
        .iter()
        .zip(&writers)
        .map(|(name, write)| (name.as_str(), write.as_ref()))
        .collect();
    let library = Library::new("throttle", &refs);
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "all six analysed", || {
        status_is(&host, |s| s.analysed == 6)
    });
    let statuses = host.statuses.lock().unwrap().clone();
    for pair in statuses.windows(2) {
        let gap = pair[1].0.duration_since(pair[0].0);
        // The gap is 200 ms in tests; a little slack for the clock.
        assert!(
            gap >= Duration::from_millis(180),
            "{gap:?} between two events"
        );
    }
    let last = &statuses.last().unwrap().1;
    assert_eq!(
        (last.analysed, last.total),
        (6, 6),
        "the final counts went out"
    );
}
