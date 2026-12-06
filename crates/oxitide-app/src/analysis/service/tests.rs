//! The job and the helper on real files in a temp library (WAVs written at test time).

use std::path::Path;
use std::time::{Duration, Instant};

use oxitide_audio::analysis::MeasureSource;
use oxitide_local::analysis::{counts, stored};
use oxitide_local::volume::VolumeKind;

use super::super::testing::{quick, tone, wait_until, write_wav, FileWriter, Library, TestHost};
use super::*;
use crate::sources::local::testing::USB;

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

/// The most files the job has had in flight at once.
fn widest(library: &Library) -> usize {
    lock(&service(library).shared.state).widest
}

/// *Tracks analysed at once* (owner, 2026-12-05): while nothing plays, the job analyses
/// that many tracks together, and every one is stored as one at a time would store it.
#[test]
fn while_nothing_plays_several_tracks_are_analysed_at_once() {
    let writers: Vec<_> = (0..6).map(|i| wav(4.0, 220.0 + 55.0 * i as f64)).collect();
    let names: Vec<String> = (0..6).map(|i| format!("{i}.wav")).collect();
    let files: Vec<FileWriter<'_>> = names
        .iter()
        .zip(&writers)
        .map(|(name, writer)| (name.as_str(), writer as &dyn Fn(&Path)))
        .collect();
    let library = Library::new("at-once", &files);
    let host = TestHost::new(&library.source);
    host.set(|inputs| inputs.tracks_at_once = 3);
    start(&library, &host);
    wait_until(LONG, "six analysed", || {
        status_is(&host, |s| s.analysed == 6 && s.total == 6 && !s.running)
    });
    assert_eq!(widest(&library), 3, "three at once, as set");
    let index = library.index();
    let ids: Vec<String> = names
        .iter()
        .map(|name| library.track(name).id().to_owned())
        .collect();
    let rows = stored(&index, VERSION, &ids).unwrap();
    assert_eq!(rows.len(), 6);
    for row in &rows {
        assert!(oxitide_audio::analysis::TrackAnalysis::from_json(&row.features).is_some());
    }
}

/// While something plays the job keeps to one track at a time, whatever the setting.
#[test]
fn while_something_plays_one_track_at_a_time_whatever_the_setting() {
    let (a, b, c) = (wav(4.0, 220.0), wav(4.0, 330.0), wav(4.0, 440.0));
    let library = Library::on_drive(
        "at-once-playing",
        VolumeKind::Internal,
        &[("a.wav", &a), ("b.wav", &b), ("c.wav", &c)],
    );
    let playing = library.track("a.wav");
    let host = TestHost::new(&library.source);
    host.set(|inputs| {
        inputs.tracks_at_once = 4;
        inputs.seen = Seen {
            playing: true,
            since_start: Some(Duration::from_secs(60)),
            remaining_ms: Some(120_000),
            current: Some(playing.clone()),
            window: Arc::default(),
        };
    });
    start(&library, &host);
    wait_until(LONG, "all three analysed during playback", || {
        status_is(&host, |s| s.analysed == 3)
    });
    assert_eq!(widest(&library), 1);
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

/// The owner's one-drive library: on a built-in drive, playing from it no longer holds
/// the analysis back.
#[test]
fn a_built_in_drive_is_analysed_while_a_file_on_it_plays() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::on_drive(
        "internal",
        VolumeKind::Internal,
        &[("a.wav", &a), ("b.wav", &b)],
    );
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
    wait_until(LONG, "both analysed during playback", || {
        status_is(&host, |s| s.analysed == 2)
    });
}

/// T51: an external disk that does not say it is an SSD waits while a file on it plays,
/// until the user marks it; the mark counts from the next pick, with no new lookup.
#[test]
fn a_marked_external_disk_is_analysed_while_a_file_on_it_plays() {
    use oxitide_local::volume::{DriveClass, SeekPenalty};
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("marked", &[("a.wav", &a), ("b.wav", &b)]);
    library
        .lookup
        .set_class(USB, DriveClass::ExternalDisk(SeekPenalty::Unknown));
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
    let looked_up = library
        .lookup
        .class_queries
        .load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(counts(&library.index(), VERSION).unwrap().analysed, 0);

    host.set(|inputs| inputs.marked_drives = vec![VolumeId::from_stored(USB)]);
    service(&library).wake();
    wait_until(LONG, "both analysed while it plays", || {
        status_is(&host, |s| s.analysed == 2)
    });
    assert_eq!(
        library
            .lookup
            .class_queries
            .load(std::sync::atomic::Ordering::SeqCst),
        looked_up,
        "the class is not asked again for the same track"
    );
}

/// "N tracks wait for a drive that's away": only the tracks still due whose drive is
/// away, from the moment the folders' poll notices until it is back.
#[test]
fn the_away_count_is_the_tracks_that_wait_for_a_drive_that_is_away() {
    let (a, b, short) = (wav(4.0, 220.0), wav(4.0, 330.0), wav(1.0, 440.0));
    let library = Library::new(
        "waits",
        &[("a.wav", &a), ("b.wav", &b), ("short.wav", &short)],
    );
    let host = TestHost::new(&library.source);
    // On battery: nothing is analysed while the counts are looked at.
    host.set(|inputs| inputs.on_battery = true);
    start(&library, &host);
    wait_until(LONG, "the first counts", || {
        status_is(&host, |s| s.total == 3 && s.away == 0)
    });
    // One analysed and one failed before the drive leaves: neither waits.
    let index = library.index();
    index
        .store_analysis(library.track("a.wav").id(), VERSION, "{}".to_owned())
        .unwrap();
    let short_track = library.track("short.wav").id().to_owned();
    let candidate = oxitide_local::analysis::candidates(
        &index,
        &Pick {
            version: VERSION,
            first: std::slice::from_ref(&short_track),
            skip_volumes: &[],
            skip_tracks: &[],
            limit: 1,
        },
    )
    .unwrap()
    .remove(0);
    index
        .record_analysis_failure(Failure {
            track: short_track,
            version: VERSION,
            reason: FailureReason::TooShort,
            size: candidate.size,
            mtime: candidate.mtime,
        })
        .unwrap();
    drop(index);

    library.unplug();
    library.source.refresh_presence();
    wait_until(LONG, "one track waiting for the drive", || {
        status_is(&host, |s| {
            s.away == 1 && s.analysed == 1 && s.failed == 1 && s.total == 3 && s.missing == 0
        })
    });
    // The scan host marks the files of a drive that left unavailable: they are still away,
    // not missing.
    library
        .index()
        .set_root_available(&crate::sources::local::testing::folder(USB, "Music"), false)
        .unwrap();
    service(&library).note_index();
    std::thread::sleep(Duration::from_millis(400));
    let status = service(&library).status();
    assert_eq!((status.away, status.missing), (1, 0), "{status:?}");

    library.plug();
    library.source.refresh_presence();
    wait_until(LONG, "nothing waiting once it is back", || {
        status_is(&host, |s| s.away == 0 && s.analysed == 1)
    });
}

/// A file deleted from a connected drive: the job finds it gone, the index marks it, and
/// the track counts as missing (not due, so the library is done) until a rescan finds the
/// file again.
#[test]
fn a_file_gone_from_a_connected_drive_counts_as_missing_until_a_rescan_finds_it() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("missing", &[("a.wav", &a), ("b.wav", &b)]);
    let gone = library.dir.join("drive").join("Music").join("b.wav");
    std::fs::remove_file(&gone).unwrap();
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "one analysed, one missing, done", || {
        status_is(&host, |s| {
            s.analysed == 1
                && s.missing == 1
                && s.failed == 0
                && s.away == 0
                && s.total == 2
                && !s.running
                && s.paused_reason.is_none()
        })
    });
    // Marked as playback marks a vanished copy: the next pick does not try it again.
    let candidates = oxitide_local::analysis::candidates(
        &library.index(),
        &Pick {
            version: VERSION,
            first: &[],
            skip_volumes: &[],
            skip_tracks: &[],
            limit: 10,
        },
    )
    .unwrap();
    assert!(candidates.is_empty(), "{candidates:?}");
    assert_eq!(counts(&library.index(), VERSION).unwrap().failed, 0);

    // It comes back, and a rescan finds it.
    wav(4.0, 330.0)(&gone);
    library.source.rescan_all().unwrap();
    wait_until(LONG, "both analysed, nothing missing", || {
        status_is(&host, |s| s.analysed == 2 && s.missing == 0)
    });
}

/// What a failed file is, looked at again: only nothing (or a folder) at its path on a
/// drive that is there is gone.
#[test]
fn a_failed_file_is_gone_only_when_its_drive_is_there_and_its_path_is_empty() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("file-now", &[("a.wav", &a), ("b.wav", &b)]);
    let lookup = library.source.lookup();
    let candidate = |name: &str| Candidate {
        track: library.track(name).id().to_owned(),
        root: crate::sources::local::testing::folder(USB, "Music"),
        relative_path: name.to_owned(),
        size: 0,
        mtime: 0,
    };
    let (a, b) = (candidate("a.wav"), candidate("b.wav"));
    let path_a = a.path(lookup.as_ref()).unwrap();
    let path_b = b.path(lookup.as_ref()).unwrap();
    assert_eq!(file_now(&path_a, &a, lookup.as_ref()), FileNow::There);
    std::fs::remove_file(&path_b).unwrap();
    assert_eq!(file_now(&path_b, &b, lookup.as_ref()), FileNow::Gone);
    // A folder where the file was is the file being gone, as playback says.
    std::fs::create_dir(&path_b).unwrap();
    assert_eq!(file_now(&path_b, &b, lookup.as_ref()), FileNow::Gone);
    // The drive was pulled out mid-read: not known.
    library.unplug();
    assert_eq!(file_now(&path_a, &a, lookup.as_ref()), FileNow::Unknown);
    assert_eq!(file_now(&path_b, &b, lookup.as_ref()), FileNow::Unknown);
    // Back under another mount point: the old path is not the file's now.
    library.lookup.attach(crate::sources::local::testing::drive(
        USB,
        &library.dir.join("elsewhere").display().to_string(),
        VolumeKind::Removable,
    ));
    assert_eq!(file_now(&path_b, &b, lookup.as_ref()), FileNow::Unknown);
}

/// A rescan that finds the file still gone removes its location, and the track with it.
#[test]
fn a_rescan_takes_a_missing_track_out_of_the_count_and_the_library() {
    let (a, b) = (wav(4.0, 220.0), wav(4.0, 330.0));
    let library = Library::new("missing-gone", &[("a.wav", &a), ("b.wav", &b)]);
    std::fs::remove_file(library.dir.join("drive").join("Music").join("b.wav")).unwrap();
    let host = TestHost::new(&library.source);
    start(&library, &host);
    wait_until(LONG, "one missing", || status_is(&host, |s| s.missing == 1));
    library.source.rescan_all().unwrap();
    wait_until(LONG, "the track gone from the count", || {
        status_is(&host, |s| s.missing == 0 && s.total == 1 && s.analysed == 1)
    });
}

/// Hidden to the tray nothing is sent; showing the window sends the latest status once.
/// A minimised window is not hidden (`window::main_hidden` stays false), so its events
/// go out as before.
#[test]
fn a_hidden_window_holds_the_status_and_gets_the_latest_once_it_shows() {
    let (a, b, c) = (wav(4.0, 220.0), wav(4.0, 330.0), wav(4.0, 440.0));
    let library = Library::new("hidden", &[("a.wav", &a), ("b.wav", &b), ("c.wav", &c)]);
    let host = TestHost::new(&library.source);
    // Visible (or minimised): events go out.
    host.set(|inputs| inputs.on_battery = true);
    start(&library, &host);
    wait_until(LONG, "an event with the window showing", || {
        status_is(&host, |s| {
            s.total == 3 && s.paused_reason == Some(PauseReason::Battery)
        })
    });

    host.hidden.store(true, Ordering::SeqCst);
    service(&library).window_changed();
    let sent = host.statuses.lock().unwrap().len();
    host.set(|inputs| inputs.on_battery = false);
    service(&library).wake();
    wait_until(LONG, "all analysed behind the hidden window", || {
        let status = service(&library).status();
        status.analysed == 3 && !status.running
    });
    // Several gaps and ticks pass.
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        host.statuses.lock().unwrap().len(),
        sent,
        "nothing is sent while hidden"
    );

    host.hidden.store(false, Ordering::SeqCst);
    service(&library).window_changed();
    wait_until(LONG, "the held status", || {
        host.statuses.lock().unwrap().len() > sent
    });
    std::thread::sleep(Duration::from_millis(600));
    let statuses = host.statuses.lock().unwrap();
    assert_eq!(statuses.len(), sent + 1, "one event");
    assert_eq!(statuses[sent].1, service(&library).status());
    assert_eq!(statuses[sent].1.analysed, 3);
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
