//! End to end (the plan's most important T43 test): real files are scanned into a temp
//! library, the analysis job analyses them with `analyze_file` and stores the JSON in
//! `local.db`, the measure cache loads it, and a real engine plays the two tracks through
//! the Local source with AutoMix on. The transition must say `stored_end` **and**
//! `stored_start`: if playback's decoded length and the analysis's `duration_s` disagreed
//! by more than 0.5 s, every stored end would silently fall back to live, and this is the
//! test that would notice.
//!
//! Formats: a 44.1 kHz FLAC, an MP3 with encoder delay and padding (LAME-style header,
//! trimmed by the gapless decoder) and a 48 kHz FLAC. Each pair shares its rate and
//! channels, so the transition overlaps instead of draining and reopening the output.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use oxitide_audio::analysis::{analyze_file, MeasureSource};
use oxitide_audio::automix::TransitionReport;
use oxitide_audio::cache::DiskCache;
use oxitide_audio::decode::PcmBuffer;
use oxitide_audio::dsp::DspSettings;
use oxitide_audio::engine::{Engine, EngineCmd};
use oxitide_audio::fetch::MapFetcher;
use oxitide_audio::output::{AudioOutput, AudioOutputSpec, NullOutput, OutputStatus};
use oxitide_audio::queue::QueueItem;
use oxitide_core::{Playback, Quality, TrackRef};

use super::testing::{quick, tone, wait_until, write_flac, FileWriter, Library, TestHost};

/// An output that takes about as long as a device to play what it is given, so the engine
/// runs ahead of it like real playback (the engine's own transition tests do the same).
struct Paced {
    inner: NullOutput,
}

impl AudioOutput for Paced {
    fn open(&mut self, spec: &AudioOutputSpec) -> oxitide_audio::Result<()> {
        self.inner.open(spec)
    }
    fn start(&mut self) -> oxitide_audio::Result<()> {
        self.inner.start()
    }
    fn write(&mut self, buf: &PcmBuffer) -> oxitide_audio::Result<()> {
        let spec = self.inner.last_spec();
        let channels = spec
            .as_ref()
            .map_or(2, |spec| usize::from(spec.info.channels.max(1)));
        let rate = spec.map_or(44_100, |spec| spec.info.sample_rate.max(1));
        let frames = buf.len() / channels;
        // A little faster than real time: the engine still runs ahead.
        std::thread::sleep(Duration::from_secs_f64(
            frames as f64 / f64::from(rate) * 0.9,
        ));
        self.inner.write(buf)
    }
    fn set_volume(&mut self, volume: f32) -> oxitide_audio::Result<()> {
        self.inner.set_volume(volume)
    }
    fn flush(&mut self) -> oxitide_audio::Result<()> {
        self.inner.flush()
    }
    fn fade_out(&mut self) -> oxitide_audio::Result<()> {
        self.inner.fade_out()
    }
    fn stop(&mut self) -> oxitide_audio::Result<()> {
        self.inner.stop()
    }
    fn status(&self) -> OutputStatus {
        self.inner.status()
    }
}

fn item(track: &TrackRef, album: &str) -> QueueItem {
    QueueItem {
        track_id: track.clone(),
        title: format!("Track on {album}"),
        artist: "OxiTide".to_owned(),
        album: album.to_owned(),
        duration_secs: 5,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

/// AutoMix on: a 1 s crossfade that trims silence, across albums.
fn automix() -> DspSettings {
    let mut settings = DspSettings::default();
    settings.crossfade.duration_ms = 1_000;
    settings.crossfade.trim_silence = true;
    settings.crossfade.skip_same_album = true;
    settings
}

/// Plays `first` then `second` of `library` through a real engine with the analysis's
/// cache as its measure source, and returns the transition's report.
fn play_pair(library: &Library, first: &TrackRef, second: &TrackRef) -> TransitionReport {
    let source = Arc::clone(&library.source);
    let cache = source.measure_cache();
    // The cache answers for both before the queue starts (no race with the loader).
    cache.want(Arc::new(vec![
        first.id().to_owned(),
        second.id().to_owned(),
    ]));
    source.analysis().expect("the analysis").wake();
    wait_until(
        Duration::from_secs(30),
        "the cache to load both tracks",
        || cache.measures(first).is_some() && cache.measures(second).is_some(),
    );

    let engine = Engine::new(
        Arc::clone(&source) as Arc<dyn Playback>,
        || Arc::new(MapFetcher::default()),
        Box::new(Paced {
            inner: NullOutput::new(),
        }),
        Quality::Lossless,
        DiskCache::new(library.dir.join("cache"), 64 * 1024 * 1024),
        true,
    );
    engine.set_measure_source(Some(cache as Arc<dyn MeasureSource>));
    let watched = Arc::downgrade(&source);
    engine.subscribe(Arc::new(move |event| {
        if let Some(source) = watched.upgrade() {
            source.playback_event(&event);
        }
    }));
    engine.set_dsp(automix());
    engine
        .handle(EngineCmd::PlayTracks {
            items: vec![item(first, "A"), item(second, "B")],
            start: 0,
        })
        .unwrap();
    wait_until(Duration::from_secs(60), "the transition", || {
        engine.state().last_transition.is_some()
    });
    let report = *engine.state().last_transition.unwrap();
    engine.handle(EngineCmd::Clear).unwrap();
    engine.shutdown();
    report
}

/// Scans `files`, lets the job analyse them, and plays the pair.
fn analysed_pair_plays_from_stored_measures(name: &str, files: [FileWriter<'_>; 2]) {
    let library = Library::new(name, &files);
    let first = library.track(files[0].0);
    let second = library.track(files[1].0);
    let host = TestHost::new(&library.source);
    library
        .source
        .attach_analysis(host.clone(), quick())
        .unwrap();
    wait_until(Duration::from_secs(120), "both tracks analysed", || {
        host.last()
            .is_some_and(|status| status.analysed == 2 && status.total == 2)
    });

    let report = play_pair(&library, &first, &second);
    eprintln!("{name}: {report:?}");
    assert!(
        report.stored_end && report.stored_start,
        "{name}: the transition planned from stored measures on both sides: {report:?}"
    );
}

#[test]
fn a_flac_pair_plays_from_its_stored_analyses() {
    let write = |hz: f64| move |path: &Path| write_flac(path, 44_100, 2, &tone(44_100, 2, 5.0, hz));
    analysed_pair_plays_from_stored_measures(
        "e2e-flac",
        [("a.flac", &write(220.0)), ("b.flac", &write(330.0))],
    );
}

#[test]
fn a_48_khz_flac_pair_plays_from_its_stored_analyses() {
    let write = |hz: f64| move |path: &Path| write_flac(path, 48_000, 2, &tone(48_000, 2, 5.0, hz));
    analysed_pair_plays_from_stored_measures(
        "e2e-flac48",
        [("a.flac", &write(220.0)), ("b.flac", &write(330.0))],
    );
}

fn mp3_fixture(name: &str) -> impl Fn(&Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/analysis")
        .join(name);
    move |path: &Path| {
        std::fs::copy(&source, path).unwrap();
    }
}

#[test]
fn an_mp3_pair_with_encoder_delay_plays_from_its_stored_analyses() {
    let a = mp3_fixture("a.mp3");
    let b = mp3_fixture("b.mp3");
    analysed_pair_plays_from_stored_measures("e2e-mp3", [("a.mp3", &a), ("b.mp3", &b)]);
}

/// The MP3 fixtures carry encoder delay and padding, and the gapless decoder trims them:
/// the analysis sees the source's 5 s (220 500 frames at 44.1 kHz), not the ~50 ms more an
/// untrimmed decode gives. (Playback decodes through the same path, which the pair test
/// above proves by planning from the stored end.)
#[test]
fn the_mp3_fixtures_decode_to_their_source_length() {
    let dir = crate::sources::local::testing::temp_dir("analysis-mp3-length");
    for name in ["a.mp3", "b.mp3"] {
        let path = dir.join(name);
        mp3_fixture(name)(&path);
        let analysis = analyze_file(&path, &AtomicBool::new(false)).expect("analysed");
        assert!(
            (analysis.duration_s - 5.0).abs() < 0.001,
            "{name}: {} s",
            analysis.duration_s
        );
    }
    let cancelled = AtomicBool::new(false);
    cancelled.store(true, Ordering::SeqCst);
    assert!(analyze_file(&dir.join("a.mp3"), &cancelled).is_err());
}
