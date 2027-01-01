//! Renderer mode against a fake `Renderer` that records its calls; the
//! tests push reports through the real channel. No network.

use super::*;
use crate::output::NullOutput;
use crate::render::{report_channel, ReportSender};
use oxitide_core::Segment;
use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Load {
        ids: Vec<String>,
        rev: u64,
        start: usize,
        position_ms: u64,
        play: bool,
    },
    Play,
    Pause,
    Seek(u64),
    Select(usize),
    SetVolume(f32),
    SetRepeat(RepeatMode),
    QueueChanged {
        ids: Vec<String>,
        rev: u64,
        current: Option<usize>,
    },
    Stop(bool),
}

fn ids(queue: &RenderQueue) -> Vec<String> {
    queue
        .items
        .iter()
        .map(|item| item.track_id.to_string())
        .collect()
}

#[derive(Default)]
struct FakeRenderer {
    calls: Mutex<Vec<(Instant, Call)>>,
    handback: Mutex<Option<Handback>>,
}

impl FakeRenderer {
    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push((Instant::now(), call));
    }
    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(_, call)| call.clone())
            .collect()
    }
    fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }
    fn volumes(&self) -> Vec<(Instant, f32)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(at, call)| match call {
                Call::SetVolume(level) => Some((*at, *level)),
                _ => None,
            })
            .collect()
    }
    fn queue_changes(&self) -> Vec<(Vec<String>, u64, Option<usize>)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::QueueChanged { ids, rev, current } => Some((ids, rev, current)),
                _ => None,
            })
            .collect()
    }
}

impl Renderer for FakeRenderer {
    fn load(&self, queue: &RenderQueue, start: usize, position_ms: u64, play: bool) {
        self.record(Call::Load {
            ids: ids(queue),
            rev: queue.rev,
            start,
            position_ms,
            play,
        });
    }
    fn play(&self) {
        self.record(Call::Play);
    }
    fn pause(&self) {
        self.record(Call::Pause);
    }
    fn seek(&self, position_ms: u64) {
        self.record(Call::Seek(position_ms));
    }
    fn select(&self, item: &RenderItem) {
        self.record(Call::Select(item.index));
    }
    fn set_volume(&self, level: f32) {
        self.record(Call::SetVolume(level));
    }
    fn set_repeat(&self, mode: RepeatMode) {
        self.record(Call::SetRepeat(mode));
    }
    fn queue_changed(&self, queue: &RenderQueue) {
        self.record(Call::QueueChanged {
            ids: ids(queue),
            rev: queue.rev,
            current: queue.current,
        });
    }
    fn stop(&self, keep_playing: bool) -> Option<Handback> {
        self.record(Call::Stop(keep_playing));
        self.handback.lock().unwrap().clone()
    }
}

struct FixtureResolver {
    plan: StreamPlan,
    calls: Arc<AtomicUsize>,
}

impl Playback for FixtureResolver {
    fn resolve(
        &self,
        _track_id: &TrackRef,
        _quality: Quality,
    ) -> std::result::Result<Resolved, SourceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Resolved::from_plan(self.plan.clone()))
    }
}

struct CountingFetcher {
    files: HashMap<String, Vec<u8>>,
    calls: Arc<AtomicUsize>,
}

impl Fetcher for CountingFetcher {
    fn get(&self, url: &str) -> Result<Vec<u8>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| Error::Fetch(format!("no fixture for {url}")))
    }
}

/// About real time at 44.1 kHz, as the engine tests pace a device.
struct PacedOutput {
    inner: NullOutput,
}

impl AudioOutput for PacedOutput {
    fn open(&mut self, spec: &AudioOutputSpec) -> Result<()> {
        self.inner.open(spec)
    }
    fn start(&mut self) -> Result<()> {
        self.inner.start()
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<()> {
        std::thread::sleep(Duration::from_micros(20) * (buf.len() / 2) as u32);
        self.inner.write(buf)
    }
    fn set_volume(&mut self, volume: f32) -> Result<()> {
        self.inner.set_volume(volume)
    }
    fn flush(&mut self) -> Result<()> {
        self.inner.flush()
    }
    fn fade_out(&mut self) -> Result<()> {
        self.inner.fade_out()
    }
    fn stop(&mut self) -> Result<()> {
        self.inner.stop()
    }
    fn status(&self) -> OutputStatus {
        self.inner.status()
    }
}

struct Rig {
    engine: Engine,
    output: NullOutput,
    resolves: Arc<AtomicUsize>,
    fetches: Arc<AtomicUsize>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
}

/// Holds whoever releases the output (`stop`) until opened: the playback
/// worker kept busy as a cast starts.
#[derive(Clone, Default)]
struct Hold(Arc<(Mutex<(bool, bool)>, std::sync::Condvar)>);

impl Hold {
    fn closed() -> Self {
        let hold = Hold::default();
        hold.0 .0.lock().unwrap().0 = true;
        hold
    }
    /// Someone is held (or was).
    fn entered(&self) -> bool {
        self.0 .0.lock().unwrap().1
    }
    fn open(&self) {
        self.0 .0.lock().unwrap().0 = false;
        self.0 .1.notify_all();
    }
    fn pass(&self) {
        let mut state = self.0 .0.lock().unwrap();
        state.1 = true;
        while state.0 {
            state = self.0 .1.wait(state).unwrap();
        }
    }
}

/// Opens the hold when the test ends, failed or not, so the worker can stop.
struct OpenOnDrop(Hold);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// `PacedOutput` whose `stop` waits for `hold`.
struct HeldOutput {
    inner: PacedOutput,
    hold: Hold,
}

impl AudioOutput for HeldOutput {
    fn open(&mut self, spec: &AudioOutputSpec) -> Result<()> {
        self.inner.open(spec)
    }
    fn start(&mut self) -> Result<()> {
        self.inner.start()
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<()> {
        self.inner.write(buf)
    }
    fn set_volume(&mut self, volume: f32) -> Result<()> {
        self.inner.set_volume(volume)
    }
    fn flush(&mut self) -> Result<()> {
        self.inner.flush()
    }
    fn fade_out(&mut self) -> Result<()> {
        self.inner.fade_out()
    }
    fn stop(&mut self) -> Result<()> {
        self.hold.pass();
        self.inner.stop()
    }
    fn status(&self) -> OutputStatus {
        self.inner.status()
    }
}

impl Rig {
    fn new() -> Self {
        Self::with_output(|output| Box::new(PacedOutput { inner: output }))
    }

    /// A rig whose engine writes to `make(the rig's output)`.
    fn with_output(make: impl FnOnce(NullOutput) -> Box<dyn AudioOutput>) -> Self {
        let bytes = std::fs::read("tests/fixtures/tone.mp4").unwrap();
        let plan = StreamPlan {
            init_url: None,
            segments: vec![Segment {
                url: "mem://tone".into(),
                start_ticks: 0,
                duration_ticks: 0,
            }],
            timescale: 0,
            codec: Some("flac".into()),
            sample_rate: Some(44100),
            bit_depth: Some(16),
            bitrate_kbps: None,
            quality: None,
            manifest_hash: None,
            replay_gain: Default::default(),
        };
        let files = HashMap::from([("mem://tone".to_string(), bytes)]);
        let output = NullOutput::new();
        let resolves = Arc::new(AtomicUsize::new(0));
        let fetches = Arc::new(AtomicUsize::new(0));
        let fetcher: Arc<dyn Fetcher> = Arc::new(CountingFetcher {
            files,
            calls: fetches.clone(),
        });
        let dir = crate::test_dirs::scratch_path("render-cache");
        let engine = Engine::new(
            Arc::new(FixtureResolver {
                plan,
                calls: resolves.clone(),
            }),
            move || fetcher,
            make(output.clone()),
            Quality::Lossless,
            DiskCache::new(dir, 64 * 1024 * 1024),
            true,
        );
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        engine.subscribe(Arc::new(move |event| sink.lock().unwrap().push(event)));
        Rig {
            engine,
            output,
            resolves,
            fetches,
            events,
        }
    }

    /// A paused queue at `start` / `position_ms`, as a restored session:
    /// nothing is fetched.
    fn restore(&self, items: Vec<QueueItem>, start: usize, position_ms: u64) {
        self.engine
            .handle(EngineCmd::RestoreSession {
                items,
                start,
                position_ms,
                shuffle: false,
                repeat: RepeatMode::Off,
            })
            .unwrap();
    }

    fn cast(&self) -> (Arc<FakeRenderer>, ReportSender) {
        let renderer = Arc::new(FakeRenderer::default());
        let (sender, receiver) = report_channel();
        self.engine
            .start_render(renderer.clone(), info(), receiver)
            .unwrap();
        (renderer, sender)
    }

    fn state(&self) -> PlaybackState {
        self.engine.state()
    }

    fn take_events(&self) -> Vec<EngineEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn now_playing(&self) -> Vec<Option<String>> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                EngineEvent::NowPlaying(item) => {
                    Some(item.as_ref().map(|item| item.track_id.to_string()))
                }
                _ => None,
            })
            .collect()
    }

    fn positions(&self) -> Vec<u64> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Position { position_ms, .. } => Some(*position_ms),
                _ => None,
            })
            .collect()
    }

    fn errors(&self) -> Vec<(String, String)> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Error { code, message } => Some((code.clone(), message.clone())),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.engine.shutdown();
    }
}

fn info() -> CastInfo {
    CastInfo {
        device_name: "Bench".into(),
        device_id: "bench-id".into(),
    }
}

fn item(id: u64) -> QueueItem {
    QueueItem {
        track_id: TrackRef::tidal(id),
        title: format!("T{id}"),
        artist: "A".into(),
        album: "B".into(),
        duration_secs: 200,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

/// The 2 s fixture's length, for tests that play on the PC.
fn short(id: u64) -> QueueItem {
    QueueItem {
        duration_secs: 2,
        ..item(id)
    }
}

fn local(name: &str) -> QueueItem {
    QueueItem {
        track_id: TrackRef::new("local", name).unwrap(),
        ..item(0)
    }
}

fn status(playing: bool, progress_ms: u64) -> RenderReport {
    RenderReport::Status {
        playing,
        buffering: false,
        progress_ms,
        duration_ms: 200_000,
    }
}

fn current(rig: &Rig, index: usize) -> RenderReport {
    let state = rig.state();
    RenderReport::Current(RenderItem {
        index,
        rev: state.queue_rev,
        track_id: state.queue[index].track_id.clone(),
    })
}

const WAIT_LIMIT: Duration = Duration::from_secs(30);

#[track_caller]
fn wait_for(mut ready: impl FnMut() -> bool) {
    let caller = std::panic::Location::caller();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !ready() {
        if Instant::now() >= deadline {
            panic!("wait_for at {caller} timed out after {WAIT_LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Wait until the report loop has applied everything sent before: a
/// `Volume` report it is sure to show.
fn settle(rig: &Rig, sender: &ReportSender, marker: f32) {
    sender.send(RenderReport::Volume(marker));
    wait_for(|| (rig.state().volume - marker).abs() < 1e-6);
}

#[test]
fn a_paused_queue_hands_over_at_its_index_and_position_and_loads_paused() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2), item(3)], 1, 1500);
    let (renderer, _sender) = rig.cast();
    let calls = renderer.calls();
    let rev = rig.state().queue_rev;
    assert_eq!(
        calls,
        vec![
            Call::Load {
                ids: vec!["tidal:1".into(), "tidal:2".into(), "tidal:3".into()],
                rev,
                start: 1,
                position_ms: 1500,
                play: false,
            },
            Call::SetRepeat(RepeatMode::Off),
        ]
    );
    let state = rig.state();
    assert_eq!(state.current_index, Some(1));
    assert_eq!(state.position_ms, 1500);
    assert!(!state.playing);
    assert_eq!(state.cast.as_deref(), Some(&info()));
    assert_eq!(state.stream, None);
    assert!(!state.bit_perfect);
    assert!(!state.dsp_active);
    assert!(state.dsp_stages.is_empty());
    assert!(!state.volume_fixed);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.resolves.load(Ordering::SeqCst), 0);
    assert_eq!(rig.fetches.load(Ordering::SeqCst), 0);
    assert_eq!(rig.output.opens(), 0);
}

#[test]
fn local_playback_hands_over_playing_and_nothing_decodes_or_fetches_while_casting() {
    let rig = Rig::new();
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: vec![short(1), short(2)],
            start: 0,
        })
        .unwrap();
    wait_for(|| !rig.output.samples().is_empty());
    let stops = rig.output.stops();
    let (renderer, sender) = rig.cast();
    let Some(Call::Load {
        start,
        play,
        position_ms,
        ..
    }) = renderer.calls().first().cloned()
    else {
        panic!("no load: {:?}", renderer.calls());
    };
    assert_eq!((start, play), (0, true));
    assert!(position_ms <= 2000);
    // The worker releases the output.
    wait_for(|| rig.output.stops() > stops);
    std::thread::sleep(Duration::from_millis(200));
    let samples = rig.output.samples().len();
    let fetches = rig.fetches.load(Ordering::SeqCst);
    let resolves = rig.resolves.load(Ordering::SeqCst);
    let opens = rig.output.opens();

    // Transport, edits and reports: all go to the renderer.
    sender.send(status(true, 500));
    rig.engine.handle(EngineCmd::PlayPause).unwrap();
    rig.engine.handle(EngineCmd::PlayPause).unwrap();
    rig.engine.handle(EngineCmd::Next).unwrap();
    rig.engine.handle(EngineCmd::Seek(700)).unwrap();
    rig.engine
        .handle(EngineCmd::Enqueue {
            items: vec![short(3)],
        })
        .unwrap();
    sender.send(current(&rig, 0));
    sender.send(status(true, 1200));
    rig.engine.set_beat_tracking(true);
    std::thread::sleep(Duration::from_millis(500));

    assert_eq!(
        rig.output.samples().len(),
        samples,
        "audio written while casting"
    );
    assert_eq!(
        rig.fetches.load(Ordering::SeqCst),
        fetches,
        "fetched while casting"
    );
    assert_eq!(
        rig.resolves.load(Ordering::SeqCst),
        resolves,
        "resolved while casting"
    );
    assert_eq!(rig.output.opens(), opens, "output opened while casting");
    assert!(
        !rig.take_events()
            .iter()
            .any(|event| matches!(event, EngineEvent::Beat(_))),
        "a beat while casting"
    );
    assert!(rig.state().playing);
}

/// T63 (T64's review): a streaming-quality change while casting is saved for the
/// PC, and its restart at the position starts nothing while casting or after the
/// handback (the device gets the quality from the app, with `updateServerInfo`).
#[test]
fn a_quality_change_while_casting_restarts_nothing_on_the_pc() {
    let rig = Rig::new();
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: vec![short(1), short(2)],
            start: 0,
        })
        .unwrap();
    wait_for(|| !rig.output.samples().is_empty());
    let stops = rig.output.stops();
    let (_renderer, sender) = rig.cast();
    wait_for(|| rig.output.stops() > stops);
    sender.send(status(true, 500));
    std::thread::sleep(Duration::from_millis(100));
    assert!(rig.state().playing);
    let samples = rig.output.samples().len();
    let resolves = rig.resolves.load(Ordering::SeqCst);
    let opens = rig.output.opens();

    rig.engine.set_quality(Quality::Max);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        rig.state().preferred_quality,
        Quality::Max,
        "kept for the PC"
    );
    assert_eq!(rig.resolves.load(Ordering::SeqCst), resolves, "resolved");
    assert_eq!(rig.output.opens(), opens, "output opened");

    rig.engine.stop_render(false).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!rig.state().playing, "the handback is paused");
    assert_eq!(rig.resolves.load(Ordering::SeqCst), resolves, "resolved");
    assert_eq!(rig.output.opens(), opens, "output opened");
    assert_eq!(rig.output.samples().len(), samples, "audio written");
}

/// T66's switch: the handback says whether the device played, and the next
/// device loads from that item and position playing as it did, with nothing
/// played or opened on the PC in between.
#[test]
fn a_switch_hands_back_paused_and_the_next_device_loads_playing_as_the_last() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2), item(3)], 0, 0);
    let (first, sender) = rig.cast();
    sender.send(current(&rig, 1));
    sender.send(status(true, 61_000));
    wait_for(|| rig.state().playing && rig.state().position_ms == 61_000);

    assert!(rig.engine.stop_render(false).unwrap(), "it was playing");
    assert!(first.calls().contains(&Call::Stop(false)));
    let state = rig.state();
    assert!(!state.playing, "paused on the PC");
    assert_eq!(state.current_index, Some(1));
    assert_eq!(state.position_ms, 61_000);

    let next = Arc::new(FakeRenderer::default());
    let (_next_sender, receiver) = report_channel();
    rig.engine
        .start_render_with(next.clone(), info(), receiver, Some(true))
        .unwrap();
    assert!(matches!(
        next.calls().first(),
        Some(Call::Load {
            start: 1,
            position_ms: 61_000,
            play: true,
            ..
        })
    ));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.output.opens(), 0, "nothing opened on the PC");
    assert_eq!(rig.resolves.load(Ordering::SeqCst), 0, "nothing resolved");

    // A paused device hands back `false`, and `None` follows the PC.
    assert!(!rig.engine.stop_render(false).unwrap());
    let third = Arc::new(FakeRenderer::default());
    let (_third_sender, receiver) = report_channel();
    rig.engine
        .start_render_with(third.clone(), info(), receiver, None)
        .unwrap();
    assert!(matches!(
        third.calls().first(),
        Some(Call::Load { play: false, .. })
    ));
}

#[test]
fn a_local_current_item_casts_from_the_next_tidal_item() {
    let rig = Rig::new();
    rig.restore(vec![local("a"), item(2), local("b"), item(4)], 0, 5000);
    let (renderer, _sender) = rig.cast();
    assert!(matches!(
        renderer.calls().first(),
        Some(Call::Load {
            start: 1,
            position_ms: 0,
            play: false,
            ..
        })
    ));
    assert_eq!(rig.state().current_index, Some(1));
    assert_eq!(rig.state().position_ms, 0);
    assert_eq!(rig.now_playing().last(), Some(&Some("tidal:2".to_string())));

    // From a Local item at the end, the cast starts at the top.
    let rig = Rig::new();
    rig.restore(vec![item(1), local("a")], 1, 0);
    let (renderer, _sender) = rig.cast();
    assert!(matches!(
        renderer.calls().first(),
        Some(Call::Load { start: 0, .. })
    ));
}

#[test]
fn a_queue_without_tidal_items_is_refused_and_stays_local() {
    let rig = Rig::new();
    rig.restore(vec![local("a"), local("b")], 0, 0);
    let renderer = Arc::new(FakeRenderer::default());
    let (_sender, receiver) = report_channel();
    let refused = rig.engine.start_render(renderer.clone(), info(), receiver);
    assert!(matches!(
        refused,
        Err(Error::Cast(CastError::NothingToCast))
    ));
    assert!(renderer.calls().is_empty());
    assert_eq!(rig.state().cast, None);

    let rig = Rig::new();
    let (_sender, receiver) = report_channel();
    assert!(matches!(
        rig.engine.start_render(renderer.clone(), info(), receiver),
        Err(Error::Cast(CastError::NothingToCast))
    ));

    // A second cast and a stop without one are refused too.
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let _cast = rig.cast();
    let (_sender, receiver) = report_channel();
    assert!(matches!(
        rig.engine.start_render(renderer, info(), receiver),
        Err(Error::Cast(CastError::AlreadyCasting))
    ));
    rig.engine.stop_render(false).unwrap();
    assert!(matches!(
        rig.engine.stop_render(false),
        Err(Error::Cast(CastError::NotCasting))
    ));
}

#[test]
fn reports_move_the_index_and_emit_now_playing_state_and_position() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2), item(3)], 0, 0);
    let (_renderer, sender) = rig.cast();
    rig.take_events();

    // Statuses inside the half-second move the position without an event.
    sender.send(status(true, 1000));
    sender.send(status(true, 1100));
    sender.send(status(true, 1200));
    settle(&rig, &sender, 0.5);
    assert!(rig.state().playing);
    assert_eq!(rig.positions(), vec![1000]);
    assert_eq!(rig.state().position_ms, 1200);
    std::thread::sleep(POSITION_INTERVAL);
    sender.send(status(true, 1800));
    wait_for(|| rig.positions() == vec![1000, 1800]);
    let states = rig
        .take_events()
        .iter()
        .filter(|event| matches!(event, EngineEvent::State(state) if state.playing))
        .count();
    assert!(states >= 1, "no playing state event");

    // The device's own advance.
    sender.send(current(&rig, 1));
    wait_for(|| rig.state().current_index == Some(1));
    assert_eq!(rig.now_playing(), vec![Some("tidal:2".to_string())]);
    assert_eq!(rig.state().position_ms, 0);

    // A paused device emits a state, and no positions.
    rig.take_events();
    sender.send(status(false, 300));
    wait_for(|| !rig.state().playing);
    sender.send(status(false, 300));
    settle(&rig, &sender, 0.4);
    assert!(rig.positions().is_empty());
    assert_eq!(rig.state().position_ms, 300);

    // Buffering shows.
    sender.send(RenderReport::Status {
        playing: true,
        buffering: true,
        progress_ms: 300,
        duration_ms: 200_000,
    });
    wait_for(|| rig.state().buffering);
}

/// Within `limit`, or the test fails naming `what`.
#[track_caller]
fn within(limit: Duration, what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "{what}: not within {limit:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The bench, 2026-12-01: a reattach a second after Play on the PC. The
/// commands reached the device, but the player bar stayed at the PC's 0:01:
/// the reports were the playback worker's to apply, and it was still busy
/// with what it handed over. They are the cast's own thread's now, so a busy
/// worker (here: held releasing the output) no longer holds them back.
#[test]
fn reports_are_followed_while_the_worker_is_still_busy() {
    let hold = Hold::closed();
    let _open = OpenOnDrop(hold.clone());
    let held = hold.clone();
    let rig = Rig::with_output(move |output| {
        Box::new(HeldOutput {
            inner: PacedOutput { inner: output },
            hold: held,
        })
    });
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: vec![short(1), short(2)],
            start: 0,
        })
        .unwrap();
    wait_for(|| !rig.output.samples().is_empty());
    let (renderer, sender) = rig.cast();
    // The worker is busy now, releasing the PC's output.
    within(Duration::from_secs(5), "the worker held", || hold.entered());
    rig.take_events();

    // What the device says reaches the engine all the same: paused at its
    // progress, then playing on (state, position) ...
    sender.send(status(false, 61_000));
    within(Duration::from_secs(3), "the device's pause", || {
        let state = rig.state();
        !state.playing && state.position_ms == 61_000
    });
    sender.send(status(true, 62_000));
    within(Duration::from_secs(3), "the device's play", || {
        rig.state().playing && rig.positions().contains(&62_000)
    });
    // ... and its own advance.
    sender.send(current(&rig, 1));
    within(Duration::from_secs(3), "the device's next item", || {
        rig.state().current_index == Some(1)
    });
    assert_eq!(rig.now_playing(), vec![Some("tidal:2".to_string())]);

    // Once the worker is free, a stop hands back as usual.
    hold.open();
    *renderer.handback.lock().unwrap() = Some(Handback {
        item: RenderItem {
            index: 1,
            rev: rig.state().queue_rev,
            track_id: TrackRef::tidal(2),
        },
        progress_ms: 900,
    });
    rig.engine.stop_render(false).unwrap();
    let state = rig.state();
    assert!(state.cast.is_none());
    assert!(!state.playing);
    assert_eq!((state.current_index, state.position_ms), (Some(1), 900));
    // The cast's loop ended with it: the receiver is gone.
    within(Duration::from_secs(3), "the loop's end", || {
        !sender.send(RenderReport::Ended)
    });
}

#[test]
fn a_report_from_an_older_revision_finds_its_track() {
    let rig = Rig::new();
    rig.restore(
        vec![item(1), item(2), item(3), item(4), item(5), item(2)],
        0,
        0,
    );
    let (_renderer, sender) = rig.cast();
    let old = rig.state();
    // An insert at the top shifts every index by one.
    rig.engine
        .handle(EngineCmd::EnqueueAt {
            index: 0,
            items: vec![item(9)],
        })
        .unwrap();
    assert_eq!(rig.state().current_index, Some(1));
    // The device reports the second track 2 by its old index, 5: it is at 6
    // now (the first one, at 2, is farther).
    sender.send(RenderReport::Current(RenderItem {
        index: 5,
        rev: old.queue_rev,
        track_id: TrackRef::tidal(2),
    }));
    wait_for(|| rig.state().current_index != Some(1));
    let index = rig.state().current_index.unwrap();
    assert_eq!(index, 6);

    // At the current revision the index is taken as it is.
    sender.send(current(&rig, 2));
    wait_for(|| rig.state().current_index == Some(2));

    // A track the queue no longer holds is ignored.
    sender.send(RenderReport::Current(RenderItem {
        index: 0,
        rev: old.queue_rev,
        track_id: TrackRef::tidal(77),
    }));
    settle(&rig, &sender, 0.3);
    assert_eq!(rig.state().current_index, Some(2));
}

#[test]
fn next_and_previous_select_by_the_engine_rules() {
    let rig = Rig::new();
    rig.restore(vec![item(1), local("x"), item(3), item(4)], 0, 0);
    let (renderer, sender) = rig.cast();
    sender.send(status(true, 0));
    wait_for(|| rig.state().playing);
    renderer.clear();

    // Next skips the Local item.
    rig.engine.handle(EngineCmd::Next).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Select(2)]);
    assert_eq!(rig.state().current_index, Some(2));
    assert_eq!(rig.now_playing().last(), Some(&Some("tidal:3".to_string())));

    // Previous within 3 s goes back past the Local item.
    renderer.clear();
    rig.engine.handle(EngineCmd::Prev).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Select(0)]);
    assert_eq!(rig.state().current_index, Some(0));

    // At the first item, Previous within 3 s does nothing.
    renderer.clear();
    rig.engine.handle(EngineCmd::Prev).unwrap();
    assert!(renderer.calls().is_empty());

    // Past 3 s it restarts the current item.
    sender.send(status(true, 3500));
    wait_for(|| rig.state().position_ms == 3500);
    rig.engine.handle(EngineCmd::Prev).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Select(0)]);
    assert_eq!(rig.state().position_ms, 0);

    // A click on the current item in the queue restarts it; on another, it
    // selects that one.
    let queue = rig.state().queue.to_vec();
    renderer.clear();
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: queue.clone(),
            start: 0,
        })
        .unwrap();
    assert!(renderer.calls().contains(&Call::Select(0)));
    // Playing already: no extra `play`.
    assert!(
        !renderer.calls().contains(&Call::Play),
        "{:?}",
        renderer.calls()
    );
    renderer.clear();
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: queue.clone(),
            start: 3,
        })
        .unwrap();
    assert!(renderer.calls().contains(&Call::Select(3)));
    assert_eq!(rig.state().current_index, Some(3));

    // Next at the end with repeat off stops, as a local Next does.
    renderer.clear();
    rig.engine.handle(EngineCmd::Next).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Pause]);
    assert!(!rig.state().playing);
    assert_eq!(rig.state().current_index, Some(3));

    // With repeat all it wraps; repeat one does not hold a user's Next.
    rig.engine
        .handle(EngineCmd::SetRepeat(RepeatMode::All))
        .unwrap();
    renderer.clear();
    rig.engine.handle(EngineCmd::Next).unwrap();
    // A paused queue starts playing at the item, as a local skip does.
    assert_eq!(renderer.calls(), vec![Call::Select(0), Call::Play]);
    assert!(rig.state().playing);
    rig.engine
        .handle(EngineCmd::SetRepeat(RepeatMode::One))
        .unwrap();
    renderer.clear();
    rig.engine.handle(EngineCmd::Next).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Select(2)]);

    // A click on a Local item plays the next TIDAL one.
    renderer.clear();
    rig.engine
        .handle(EngineCmd::PlayTracks {
            items: queue,
            start: 1,
        })
        .unwrap();
    assert!(renderer.calls().contains(&Call::Select(2)));
}

#[test]
fn every_queue_edit_reaches_queue_changed_with_a_bumped_rev() {
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let (renderer, _sender) = rig.cast();
    // A play while casting returns its context, as a local play does.
    let context = rig
        .engine
        .play(EngineCmd::PlayContext {
            items: vec![item(1), item(2), item(3), item(4), item(5)],
            start: 0,
        })
        .unwrap();
    assert_eq!(renderer.queue_changes().len(), 1);
    let mut autoplay = item(30);
    autoplay.autoplay = true;
    type Edit = Box<dyn Fn(&Engine)>;
    let edits: Vec<(&str, Edit)> = vec![
        (
            "enqueue",
            Box::new(|e: &Engine| {
                e.handle(EngineCmd::Enqueue {
                    items: vec![item(10)],
                })
                .unwrap()
            }),
        ),
        (
            "play next",
            Box::new(|e: &Engine| {
                e.handle(EngineCmd::EnqueueNext {
                    items: vec![item(11)],
                })
                .unwrap()
            }),
        ),
        (
            "insert",
            Box::new(|e: &Engine| {
                e.handle(EngineCmd::EnqueueAt {
                    index: 3,
                    items: vec![item(12)],
                })
                .unwrap()
            }),
        ),
        (
            "remove",
            Box::new(|e: &Engine| e.handle(EngineCmd::Remove(4)).unwrap()),
        ),
        (
            "reorder",
            Box::new(|e: &Engine| e.handle(EngineCmd::Reorder { from: 1, to: 5 }).unwrap()),
        ),
        (
            "autoplay",
            Box::new(move |e: &Engine| {
                e.handle(EngineCmd::Enqueue {
                    items: vec![autoplay.clone()],
                })
                .unwrap()
            }),
        ),
        (
            "extend_context",
            Box::new(
                move |e: &Engine| assert!(e.extend_context(vec![item(20), item(21)], context)),
            ),
        ),
        (
            "shuffle on",
            Box::new(|e: &Engine| e.handle(EngineCmd::SetShuffle(true)).unwrap()),
        ),
        (
            "shuffle off",
            Box::new(|e: &Engine| e.handle(EngineCmd::SetShuffle(false)).unwrap()),
        ),
        (
            "play",
            Box::new(|e: &Engine| {
                e.handle(EngineCmd::PlayContext {
                    items: vec![item(40), item(41)],
                    start: 1,
                })
                .unwrap()
            }),
        ),
        (
            "clear",
            Box::new(|e: &Engine| e.handle(EngineCmd::Clear).unwrap()),
        ),
    ];
    let mut last_rev = rig.state().queue_rev;
    let mut before_shuffle: Vec<String> = Vec::new();
    for (name, edit) in &edits {
        if *name == "shuffle on" {
            before_shuffle = rig
                .state()
                .queue
                .iter()
                .map(|item| item.track_id.to_string())
                .collect();
        }
        renderer.clear();
        edit(&rig.engine);
        let state = rig.state();
        let changes = renderer.queue_changes();
        assert_eq!(changes.len(), 1, "{name}: {:?}", renderer.calls());
        let (ids, rev, current) = changes[0].clone();
        assert!(rev > last_rev, "{name}: rev {rev} after {last_rev}");
        assert_eq!(rev, state.queue_rev, "{name}");
        assert_eq!(current, state.current_index, "{name}");
        let shown: Vec<String> = state
            .queue
            .iter()
            .map(|item| item.track_id.to_string())
            .collect();
        assert_eq!(ids, shown, "{name}");
        let sorted = |mut list: Vec<String>| {
            list.sort();
            list
        };
        match *name {
            // Shuffle is a reorder: the same items, the current one on top,
            // and nothing else sent for it.
            "shuffle on" => {
                assert_eq!(sorted(ids.clone()), sorted(before_shuffle.clone()));
                assert_eq!(current, Some(0));
                assert_eq!(renderer.calls().len(), 1, "{:?}", renderer.calls());
            }
            "shuffle off" => {
                assert_eq!(sorted(ids.clone()), sorted(before_shuffle.clone()));
                assert_eq!(renderer.calls().len(), 1, "{:?}", renderer.calls());
            }
            "play" => {
                assert_eq!(current, Some(1));
                assert!(renderer.calls().contains(&Call::Select(1)));
            }
            "clear" => {
                assert!(ids.is_empty());
                assert_eq!(current, None);
                assert!(renderer.calls().contains(&Call::Pause));
            }
            _ => {}
        }
        last_rev = rev;
    }
}

/// Issue #136: the content filters check the queue while it plays, on a
/// device too.
#[test]
fn blocked_tracks_leave_the_queue_on_the_device() {
    let blocked = |ids: &[u64]| {
        ids.iter()
            .copied()
            .map(TrackRef::tidal)
            .collect::<HashSet<_>>()
    };
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let (renderer, _sender) = rig.cast();
    rig.engine
        .handle(EngineCmd::PlayContext {
            items: vec![item(1), item(2), item(3), item(4), local("a")],
            start: 1,
        })
        .unwrap();
    let last_queue = || renderer.queue_changes().pop().expect("a queue change");

    // Upcoming and earlier tracks go, and playback is left alone.
    renderer.clear();
    rig.engine.remove_tracks(&blocked(&[1, 4])).unwrap();
    assert_eq!(renderer.calls().len(), 1, "{:?}", renderer.calls());
    let (ids, rev, current) = last_queue();
    assert_eq!(ids, vec!["tidal:2", "tidal:3", "local:a"]);
    assert_eq!((rev, current), (rig.state().queue_rev, Some(0)));

    // The playing one gives way to the next, and the device drops it as well.
    renderer.clear();
    rig.engine.remove_tracks(&blocked(&[2])).unwrap();
    assert!(renderer.calls().contains(&Call::Select(1)));
    assert!(!renderer.calls().contains(&Call::Pause));
    let (ids, rev, current) = last_queue();
    assert_eq!(ids, vec!["tidal:3", "local:a"]);
    assert_eq!((rev, current), (rig.state().queue_rev, Some(0)));
    assert!(rig.state().playing);

    // Only a local file follows, which the device cannot play: it pauses, and
    // the blocked track leaves the queue all the same.
    renderer.clear();
    rig.engine.remove_tracks(&blocked(&[3])).unwrap();
    assert!(renderer.calls().contains(&Call::Pause));
    assert_eq!(last_queue().0, vec!["local:a"]);
    let state = rig.state();
    assert!(!state.playing);
    assert_eq!(state.current_index, Some(0));
}

#[test]
fn ended_ends_the_queue_as_a_local_end_does() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2)], 1, 0);
    let (renderer, sender) = rig.cast();
    sender.send(status(true, 199_000));
    wait_for(|| rig.state().playing);
    rig.take_events();
    sender.send(RenderReport::Ended);
    wait_for(|| rig.state().ended);
    let state = rig.state();
    assert!(!state.playing);
    assert_eq!(state.current_index, Some(1));
    assert_eq!(rig.now_playing(), vec![None]);

    // Play after the end starts the last item over.
    renderer.clear();
    rig.engine.handle(EngineCmd::PlayPause).unwrap();
    assert_eq!(renderer.calls(), vec![Call::Select(1), Call::Play]);
    assert!(rig.state().playing);
    assert!(!rig.state().ended);
}

#[test]
fn volume_follows_the_device_and_the_pc_volume_comes_back_on_handback() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2)], 0, 0);
    rig.engine.handle(EngineCmd::SetVolume(0.4)).unwrap();
    let (renderer, sender) = rig.cast();
    sender.send(RenderReport::Volume(0.2));
    wait_for(|| (rig.state().volume - 0.2).abs() < 1e-6);
    assert!(!rig.state().volume_fixed);

    renderer.clear();
    let burst = Instant::now();
    rig.engine.handle(EngineCmd::SetVolume(0.3)).unwrap();
    assert!((rig.state().volume - 0.3).abs() < 1e-6);
    // A burst is held to one change per 100 ms; the last level lands.
    rig.engine.handle(EngineCmd::SetVolume(0.5)).unwrap();
    rig.engine.handle(EngineCmd::SetVolume(0.6)).unwrap();
    rig.engine.handle(EngineCmd::SetVolume(0.7)).unwrap();
    let burst = burst.elapsed();
    wait_for(|| {
        renderer
            .volumes()
            .last()
            .is_some_and(|(_, v)| (*v - 0.7).abs() < 1e-6)
    });
    let volumes = renderer.volumes();
    assert!((volumes[0].1 - 0.3).abs() < 1e-6, "{volumes:?}");
    for pair in volumes.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= VOLUME_INTERVAL, "{volumes:?}");
    }
    if burst < VOLUME_INTERVAL {
        assert_eq!(volumes.len(), 2, "the burst was not coalesced: {volumes:?}");
    }
    assert!((rig.state().volume - 0.7).abs() < 1e-6);

    rig.engine.stop_render(false).unwrap();
    let state = rig.state();
    assert_eq!(state.cast, None);
    assert!(
        (state.volume - 0.4).abs() < 1e-6,
        "PC volume {}",
        state.volume
    );
}

#[test]
fn handback_leaves_the_engine_paused_at_the_returned_item_and_progress() {
    let rig = Rig::new();
    rig.restore(vec![short(1), short(2), short(3)], 0, 0);
    let (renderer, sender) = rig.cast();
    sender.send(status(true, 400));
    wait_for(|| rig.state().playing);
    *renderer.handback.lock().unwrap() = Some(Handback {
        item: RenderItem {
            index: 2,
            rev: rig.state().queue_rev,
            track_id: TrackRef::tidal(3),
        },
        progress_ms: 1500,
    });
    rig.take_events();
    rig.engine.stop_render(false).unwrap();
    assert_eq!(renderer.calls().last(), Some(&Call::Stop(false)));
    let state = rig.state();
    assert_eq!(state.cast, None);
    assert!(!state.playing);
    assert_eq!(state.current_index, Some(2));
    assert_eq!(state.position_ms, 1500);
    assert_eq!(rig.now_playing(), vec![Some("tidal:3".to_string())]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        rig.fetches.load(Ordering::SeqCst),
        0,
        "the PC started by itself"
    );
    assert_eq!(rig.output.opens(), 0);

    // Play resumes on the PC at the device's position.
    rig.engine.handle(EngineCmd::PlayPause).unwrap();
    wait_for(|| !rig.engine.state().playing);
    let written = rig.output.samples().len();
    assert!(written > 0, "nothing played on the PC");
    // 0.5 s of stereo 44.1 kHz is 44 100 samples; the whole 2 s is 176 400.
    assert!(
        written < 100_000,
        "resumed from the start: {written} samples"
    );
}

#[test]
fn a_handback_without_an_answer_keeps_the_engines_last_known_item() {
    let rig = Rig::new();
    rig.restore(vec![item(1), item(2)], 0, 0);
    let (renderer, sender) = rig.cast();
    sender.send(status(true, 100));
    sender.send(current(&rig, 1));
    sender.send(status(true, 2500));
    wait_for(|| rig.state().position_ms == 2500 && rig.state().current_index == Some(1));
    rig.engine.stop_render(true).unwrap();
    assert_eq!(renderer.calls().last(), Some(&Call::Stop(true)));
    let state = rig.state();
    assert_eq!(state.current_index, Some(1));
    assert_eq!(state.position_ms, 2500);
    assert!(!state.playing);
    // Reports after the handback change nothing.
    sender.send(status(true, 9000));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.state().position_ms, 2500);
    assert!(!rig.state().playing);
}

#[test]
fn the_sleep_fade_steps_the_device_volume_then_pauses_and_restores_it() {
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let (renderer, sender) = rig.cast();
    sender.send(status(true, 0));
    settle(&rig, &sender, 0.8);
    assert!(rig.state().playing);
    renderer.clear();
    rig.engine
        .handle(EngineCmd::FadeAndPause { duration_ms: 600 })
        .unwrap();
    wait_for(|| renderer.calls().contains(&Call::Pause));
    wait_for(|| !rig.state().playing);
    let calls = renderer.calls();
    let pause = calls.iter().position(|call| *call == Call::Pause).unwrap();
    assert_eq!(
        calls.get(pause + 1),
        Some(&Call::SetVolume(0.8)),
        "{calls:?}"
    );
    let steps: Vec<(Instant, f32)> = renderer.volumes();
    let steps = &steps[..steps.len() - 1];
    assert!(steps.len() >= 3, "{calls:?}");
    for pair in steps.windows(2) {
        assert!(pair[1].1 <= pair[0].1, "the fade went up: {calls:?}");
        // Recorded as each call is made, just before the step's time is.
        assert!(
            pair[1].0 - pair[0].0 >= FADE_STEP - Duration::from_millis(2),
            "steps closer than 100 ms"
        );
    }
    assert!(steps[0].1 <= 0.8);
    assert!((rig.state().volume - 0.8).abs() < 1e-6);

    // Play/pause during a fade cancels it and puts the volume back.
    sender.send(status(true, 0));
    wait_for(|| rig.state().playing);
    rig.engine
        .handle(EngineCmd::FadeAndPause {
            duration_ms: 10_000,
        })
        .unwrap();
    wait_for(|| renderer.volumes().len() > steps.len() + 2);
    rig.engine.handle(EngineCmd::PlayPause).unwrap();
    // A step may land just before the command; nothing after it.
    let after = renderer.calls();
    assert!(
        after.ends_with(&[Call::SetVolume(0.8), Call::Pause]),
        "{after:?}"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(renderer.calls().len(), after.len(), "the fade went on");
    assert!((rig.state().volume - 0.8).abs() < 1e-6);
}

#[test]
fn errors_and_a_lost_device_are_passed_out() {
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let (_renderer, sender) = rig.cast();
    sender.send(RenderReport::Error {
        code: "server".into(),
        message: "Bench couldn't reach TIDAL".into(),
    });
    sender.send(RenderReport::Lost);
    wait_for(|| rig.errors().len() == 2);
    assert_eq!(
        rig.errors(),
        vec![
            (
                "cast_server".to_string(),
                "Bench couldn't reach TIDAL".to_string()
            ),
            (
                "cast_lost".to_string(),
                "lost connection to Bench".to_string()
            ),
        ]
    );
    // The cast goes on until the app ends it.
    assert!(rig.state().cast.is_some());

    // A renderer that drops its sender is lost too.
    drop(sender);
    wait_for(|| rig.errors().len() == 3);
    assert_eq!(rig.errors()[2].0, "cast_lost");
}

#[test]
fn a_state_that_is_not_casting_serializes_as_before() {
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let value = serde_json::to_value(rig.state()).unwrap();
    assert!(value.get("cast").is_none());
    let _cast = rig.cast();
    let value = serde_json::to_value(rig.state()).unwrap();
    assert_eq!(value["cast"]["device_name"], "Bench");
}

#[test]
fn shutdown_ends_the_report_loop() {
    let rig = Rig::new();
    rig.restore(vec![item(1)], 0, 0);
    let (_renderer, sender) = rig.cast();
    // The cast's report loop owns the receiver while it follows the cast.
    wait_for(|| {
        rig.engine
            .inner
            .render
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|state| state.reports.is_none())
    });
    rig.engine.shutdown();
    // The loop drops the receiver as it ends: sends start failing.
    wait_for(|| !sender.send(RenderReport::Ended));
}
