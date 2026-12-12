//! AutoMix2 in the engine (AM2-D10): AutoMix's path, generalised.
//!
//! - **Maps.** When AutoMix2 is on, the current and next tracks' maps are
//!   asked of the `MapStore`, which maps a local file or a TIDAL track's
//!   committed cache file in the background (`note_local_file`, `tick`).
//! - **Plan ahead.** Once both maps are there, the transition is planned on
//!   a helper thread, long before the end. The plan says how much of the
//!   outgoing track to hold back (`Needs::hold_s`, bounded by a byte
//!   budget) and how much of the next track's opening to pre-read (for the
//!   beat alignment).
//! - **Render at the decoder's end.** With the whole tail held back, the
//!   outgoing deck is rendered on a helper thread while the tail keeps
//!   playing (`begin_render`); a render not back by the plan's start, a map
//!   that does not fit the tail, or anything else unusual hands the
//!   transition to AutoMix as configured (the caller's fallback).
//! - **Hand over.** The outgoing deck up to the incoming start plays as the
//!   outgoing track's own audio; the rest rides in the `Handoff` and is
//!   mixed into the incoming track by `Incoming`, which also runs the
//!   incoming automation (`IncomingChain`) on the worker. After the overlap
//!   every sample passes untouched.
//!
//! With AutoMix2 off none of this runs.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use oxitide_core::TrackRef;

use crate::automix2::map::TrackMap;
use crate::automix2::plan::{candidates, Intensity, PlanInput, Recipe, TransitionScript};
use crate::automix2::render::{mix_sample, render_outgoing, DeckAudio, IncomingChain, Outgoing};
use crate::automix2::store::MapStore;
use crate::automix2::structure::analyse;
use crate::automix2::Am2Report;
use crate::decode::PcmBuffer;
use crate::dsp::{extend_normalized, f64_to_i32, CrossfadeSettings, Tail};
use crate::queue::same_track;

use super::{Inner, TrackStream};

/// Memory the held-back tail may take for AutoMix2 (PCM buffers, 4 bytes a
/// sample), and the longest hold-back however small the format.
const HOLD_BUDGET_BYTES: f64 = 96.0e6;
const HOLD_MAX_S: f64 = 150.0;
/// The pre-read opening keeps PCM buffers plus a planning copy (8 bytes a
/// sample): this much memory, and at most this long.
const HEAD_BUDGET_BYTES: f64 = 64.0e6;
const HEAD_MAX_S: f64 = 75.0;
/// Untouched outgoing audio held back before the plan's start, so the
/// render runs while it plays; and the warm-up the render reads before 0.
const RENDER_LEAD_S: f64 = 8.0;
const WARM_S: f64 = 0.6;
/// The incoming audio the beat alignment reads past the entry, at most.
const ALIGN_S: f64 = 16.0;
/// A map whose length differs from the decoded tail's end by more than this
/// is not that track (as `STORED_LENGTH_TOLERANCE_S`).
const LENGTH_TOLERANCE_S: f64 = 0.5;
/// Recipes remembered for variety (AM2-D11).
const RECENT: usize = 3;
/// Local files remembered for the map analyser.
const PATHS: usize = 8;

/// What a ready plan needs from the session.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Needs {
    /// Seconds of the outgoing track to hold back (0: no plan).
    pub hold_s: f64,
    /// Seconds of the next track's opening to pre-read.
    pub head_s: f64,
}

#[derive(Clone)]
pub(super) struct Planned {
    pub script: TransitionScript,
    pub a_duration_s: f64,
}

struct PlanSlot {
    a: TrackRef,
    b: TrackRef,
    intensity: Intensity,
    rx: Option<Receiver<Option<Planned>>>,
    ready: Option<Option<Planned>>,
}

/// The engine's AutoMix2 state (in `Inner`).
#[derive(Default)]
pub(super) struct Am2 {
    pub store: Mutex<Option<MapStore>>,
    paths: Mutex<VecDeque<(TrackRef, PathBuf)>>,
    plan: Mutex<Option<PlanSlot>>,
    recent: Mutex<Vec<Recipe>>,
}

/// Whether AutoMix2 is wanted for transitions under `settings`.
pub(super) fn wanted(settings: &CrossfadeSettings) -> bool {
    settings.automix2 && settings.duration_ms > 0
}

fn store(inner: &Inner) -> Option<MapStore> {
    inner.am2.store.lock().unwrap().clone()
}

/// A local file was opened for `track`: remember where (the analyser reads
/// it) and ask for its map when AutoMix2 is on.
pub(super) fn note_local_file(inner: &Inner, track: &TrackRef, path: &Path) {
    {
        let mut paths = inner.am2.paths.lock().unwrap();
        paths.retain(|(t, _)| !same_track(t, track));
        paths.push_back((track.clone(), path.to_path_buf()));
        while paths.len() > PATHS {
            paths.pop_front();
        }
    }
    if wanted(&inner.dsp.lock().unwrap().crossfade) {
        if let Some(store) = store(inner) {
            store.request(track, path);
        }
    }
}

/// Where `stream`'s audio can be read whole: its local file, or its
/// committed cache file.
fn source_file(inner: &Inner, stream: &TrackStream) -> Option<PathBuf> {
    let track = &stream.item.track_id;
    if let Some(path) = inner
        .am2
        .paths
        .lock()
        .unwrap()
        .iter()
        .find(|(t, _)| same_track(t, track))
        .map(|(_, p)| p.clone())
    {
        return Some(path);
    }
    let key = stream.cache_key.lock().unwrap().clone()?;
    inner.cache.lookup(&key)
}

/// The map of `stream`'s track, asking for it when missing.
fn map_of(inner: &Inner, store: &MapStore, stream: &TrackStream) -> Option<Arc<TrackMap>> {
    let track = &stream.item.track_id;
    if let Some(map) = store.get(track) {
        return Some(map);
    }
    if let Some(path) = source_file(inner, stream) {
        store.request(track, &path);
    }
    None
}

/// Seconds of PCM that fit `budget` bytes at `rate` × `channels`.
fn seconds_in(budget: f64, bytes_per_sample: f64, rate: u32, channels: u16) -> f64 {
    budget / (rate.max(1) as f64 * channels.max(1) as f64 * bytes_per_sample)
}

/// Called from the outgoing track's loop (cheap; the caller rate-limits
/// it): asks for maps, plans ahead once both are there, and says what a
/// ready plan needs.
pub(super) fn tick(
    inner: &Arc<Inner>,
    current: &TrackStream,
    next: Option<&TrackStream>,
    settings: &CrossfadeSettings,
    rate: u32,
    channels: u16,
) -> Needs {
    let Some(next) = next.filter(|_| wanted(settings)) else {
        return Needs::default();
    };
    let Some(store) = store(inner) else {
        return Needs::default();
    };
    let (a_id, b_id) = (&current.item.track_id, &next.item.track_id);
    let intensity = settings.automix2_intensity;
    let mut slot = inner.am2.plan.lock().unwrap();
    let fresh = slot.as_ref().is_some_and(|s| {
        same_track(&s.a, a_id) && same_track(&s.b, b_id) && s.intensity == intensity
    });
    if !fresh {
        // Ask for both maps; plan once both are there.
        let a_map = map_of(inner, &store, current);
        let b_map = map_of(inner, &store, next);
        let (Some(a_map), Some(b_map)) = (a_map, b_map) else {
            if slot.as_ref().is_some_and(|s| !same_track(&s.a, a_id)) {
                *slot = None;
            }
            return Needs::default();
        };
        let b_info = next.pending_info;
        let b_rate = b_info.map_or(rate, |i| i.sample_rate);
        let b_channels = b_info.map_or(channels, |i| i.channels);
        let hold_cap = seconds_in(HOLD_BUDGET_BYTES, 4.0, rate, channels).min(HOLD_MAX_S);
        let head_cap = seconds_in(HEAD_BUDGET_BYTES, 12.0, b_rate, b_channels).min(HEAD_MAX_S);
        let recent = inner.am2.recent.lock().unwrap().clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let notify = inner.clone();
        let spawned = std::thread::Builder::new()
            .name("oxitide-automix2-plan".into())
            .spawn(move || {
                let (sa, sb) = (analyse(&a_map), analyse(&b_map));
                let inp = PlanInput {
                    a: &a_map,
                    sa: &sa,
                    b: &b_map,
                    sb: &sb,
                    intensity,
                    // Room for the render lead and the warm-up before 0.
                    a_earliest_s: (a_map.duration_s - hold_cap + RENDER_LEAD_S + WARM_S).max(0.0),
                    b_latest_entry_s: (head_cap - ALIGN_S).max(0.0),
                    recent: &recent,
                };
                let planned = candidates(&inp).into_iter().next().map(|c| Planned {
                    script: c.script,
                    a_duration_s: a_map.duration_s,
                });
                let _ = tx.send(planned);
                notify.notify_worker();
            });
        *slot = Some(PlanSlot {
            a: a_id.clone(),
            b: b_id.clone(),
            intensity,
            rx: spawned.ok().map(|_| rx),
            ready: None,
        });
    }
    let Some(s) = slot.as_mut() else {
        return Needs::default();
    };
    if s.ready.is_none() {
        match s.rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(planned)) => s.ready = Some(planned),
            Some(Err(TryRecvError::Empty)) => {}
            _ => s.ready = Some(None),
        }
    }
    match s.ready.as_ref() {
        Some(Some(p)) => {
            let script = &p.script;
            Needs {
                hold_s: p.a_duration_s - script.a_start_s + RENDER_LEAD_S + WARM_S,
                head_s: (script.b_entry_s + (script.end_t - script.b_start_t).min(ALIGN_S) + 1.0)
                    .min(HEAD_MAX_S),
            }
        }
        _ => Needs::default(),
    }
}

/// The ready plan for `a` → `b` at `intensity`, taken (one transition).
fn take_plan(inner: &Inner, a: &TrackRef, b: &TrackRef, intensity: Intensity) -> Option<Planned> {
    let mut slot = inner.am2.plan.lock().unwrap();
    let s = slot.as_ref()?;
    if !(same_track(&s.a, a) && same_track(&s.b, b) && s.intensity == intensity) {
        return None;
    }
    let planned = s.ready.clone().flatten();
    *slot = None;
    planned
}

/// An outgoing deck rendering on a helper thread while the tail plays.
pub(super) struct PendingRender {
    rx: Receiver<Outgoing>,
    pub script: TransitionScript,
    /// The outgoing frame (on its own timeline) of script time 0.
    pub start_frame: u64,
    pub intensity: Intensity,
}

impl PendingRender {
    pub fn try_take(&self) -> Option<Outgoing> {
        self.rx.try_recv().ok()
    }
}

/// At the outgoing decoder's end (the FIFO is the whole tail): start
/// rendering the planned transition, or `None` when there is no usable plan
/// (AutoMix as configured plans it instead).
#[allow(clippy::too_many_arguments)]
pub(super) fn begin_render(
    inner: &Arc<Inner>,
    settings: &CrossfadeSettings,
    a_track: &TrackRef,
    head_track: Option<&TrackRef>,
    fifo: &VecDeque<PcmBuffer>,
    fifo_start_frame: u64,
    channels: u16,
    rate: u32,
    head: Option<&(Vec<f64>, crate::decode::StreamInfo)>,
    gain_shift_db: f64,
) -> Option<PendingRender> {
    if !wanted(settings) {
        return None;
    }
    let b_track = head_track?;
    let planned = take_plan(inner, a_track, b_track, settings.automix2_intensity)?;
    let ch = channels.max(1) as usize;
    let fifo_frames: u64 = fifo.iter().map(|b| b.frames(channels)).sum();
    let r = rate.max(1) as f64;
    let tail_end_s = (fifo_start_frame + fifo_frames) as f64 / r;
    let fifo_start_s = fifo_start_frame as f64 / r;
    let mut script = planned.script;
    if (planned.a_duration_s - tail_end_s).abs() > LENGTH_TOLERANCE_S {
        tracing::info!(
            "AutoMix2: the map of {a_track} is for {:.2} s, the tail ends at {tail_end_s:.2} s; AutoMix plans",
            planned.a_duration_s
        );
        return None;
    }
    // The render reads from a little before 0 (past the track's end it
    // reads silence) and must finish while the untouched part plays.
    if script.a_start_s - WARM_S < fifo_start_s || script.a_start_s >= tail_end_s {
        tracing::info!(
            "AutoMix2: the plan starts at {:.2} s, the held-back tail at {fifo_start_s:.2} s; AutoMix plans",
            script.a_start_s
        );
        return None;
    }
    // Levels: the plan matched un-gained maps; each deck plays with its own
    // ReplayGain, so the incoming gain moves by the difference.
    if gain_shift_db.abs() > 1e-6 {
        for p in &mut script.b.gain_db.points {
            if p.1 > crate::automix2::dsp::KILL_DB {
                p.1 = (p.1 + gain_shift_db).min(6.0);
            }
        }
    }
    let mut a_samples: Vec<f64> = Vec::with_capacity(fifo_frames as usize * ch);
    for buf in fifo {
        extend_normalized(&mut a_samples, buf);
    }
    let a_samples: Vec<f32> = a_samples.into_iter().map(|s| s as f32).collect();
    let b_head: Option<(Vec<f32>, usize, u32)> = head.map(|(samples, info)| {
        (
            samples.iter().map(|&s| s as f32).collect(),
            info.channels as usize,
            info.sample_rate,
        )
    });
    let from_t = (fifo_start_s - script.a_start_s).max(-WARM_S);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let notify = inner.clone();
    let job = script.clone();
    std::thread::Builder::new()
        .name("oxitide-automix2-render".into())
        .spawn(move || {
            let a = DeckAudio {
                samples: &a_samples,
                channels: ch,
                rate,
                start_s: fifo_start_s,
            };
            let b = b_head.as_ref().map(|(samples, b_ch, b_rate)| DeckAudio {
                samples,
                channels: *b_ch,
                rate: *b_rate,
                start_s: 0.0,
            });
            let _ = tx.send(render_outgoing(&job, a, b, rate, ch, from_t));
            notify.notify_worker();
        })
        .ok()?;
    Some(PendingRender {
        rx,
        start_frame: (script.a_start_s * r).round().max(0.0) as u64,
        script,
        intensity: settings.automix2_intensity,
    })
}

/// Remember a recipe that played (variety).
pub(super) fn played(inner: &Inner, recipe: Recipe) {
    let mut recent = inner.am2.recent.lock().unwrap();
    recent.insert(0, recipe);
    recent.truncate(RECENT);
}

/// The report block of a rendered transition.
pub(super) fn report(
    script: &TransitionScript,
    intensity: Intensity,
    deck: &Outgoing,
) -> Am2Report {
    let r = &script.report;
    Am2Report {
        recipe: script.recipe,
        intensity,
        exit_s: r.exit_s,
        entry_s: r.entry_s,
        overlap_ms: (r.overlap_s * 1000.0).round().max(0.0) as u32,
        bars: r.bars.map(|b| b as u32),
        glide_pct: r.glide_pct,
        cost: r.cost,
        why: r.why.clone(),
        alignment: deck.alignment.as_ref().map(|a| a.summary()),
    }
}

/// The outgoing deck's frames `[from, to)` as a buffer in the stream's
/// representation (`int`: `i32`).
pub(super) fn deck_buffer(deck: &Outgoing, from: usize, to: usize, int: bool) -> PcmBuffer {
    let ch = deck.channels;
    let to = to.min(deck.frames());
    let from = from.min(to);
    let part = &deck.samples[from * ch..to * ch];
    if int {
        PcmBuffer::I32(part.iter().map(|&s| f64_to_i32(s as f64)).collect())
    } else {
        PcmBuffer::F32(part.to_vec())
    }
}

/// The rest of the outgoing deck on its way into the next track, and the
/// incoming automation.
pub(super) struct Am2Handoff {
    /// Interleaved, normalized, from the incoming start.
    pub deck: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
    pub script: TransitionScript,
}

impl Am2Handoff {
    /// The deck at another rate / channel count (a converted next track).
    pub fn converted(self, to_rate: u32, to_channels: usize) -> Self {
        if self.rate == to_rate && self.channels == to_channels {
            return self;
        }
        let tail = Tail::from_normalized(
            self.deck.iter().map(|&s| s as f64).collect(),
            self.channels,
            false,
        )
        .converted(self.rate, to_rate, to_channels);
        Self {
            deck: tail.remaining().iter().map(|&s| s as f32).collect(),
            channels: to_channels.max(1),
            rate: to_rate,
            script: self.script,
        }
    }

    /// Whatever is left, faded out on its own over a second (the outputs
    /// could not overlap), as a buffer.
    pub fn fade_out(&self, int: bool) -> PcmBuffer {
        let ch = self.channels.max(1);
        let fade = (self.rate as usize).max(1);
        let frames = (self.deck.len() / ch).min(fade);
        let values = (0..frames * ch).map(|i| {
            let g = 1.0 - (i / ch) as f64 / frames.max(1) as f64;
            self.deck[i] as f64 * g
        });
        if int {
            PcmBuffer::I32(values.map(f64_to_i32).collect())
        } else {
            PcmBuffer::F32(values.map(|v| v as f32).collect())
        }
    }
}

/// Mixes the outgoing deck into the incoming track's buffers and runs the
/// incoming automation, from the incoming track's first frame (after its
/// skip). Done once both are through: later buffers pass untouched.
pub(super) struct Incoming {
    deck: Vec<f32>,
    channels: usize,
    cursor: usize,
    /// `None`: no automation (the plan was for another track); the deck
    /// then fades out over its first second.
    chain: Option<IncomingChain>,
    fade_frames: usize,
    /// The representation the incoming buffers arrive in.
    int: bool,
}

impl Incoming {
    pub fn new(handoff: Am2Handoff) -> Self {
        Self {
            chain: Some(IncomingChain::new(
                &handoff.script,
                handoff.rate,
                handoff.channels,
            )),
            deck: handoff.deck,
            channels: handoff.channels.max(1),
            cursor: 0,
            fade_frames: 0,
            int: false,
        }
    }

    /// The deck only, faded out over a second.
    pub fn fade_only(handoff: Am2Handoff) -> Self {
        let channels = handoff.channels.max(1);
        let fade_frames = (handoff.rate as usize).max(1);
        let mut deck = handoff.deck;
        deck.truncate(fade_frames * channels);
        Self {
            deck,
            channels,
            cursor: 0,
            chain: None,
            fade_frames,
            int: false,
        }
    }

    pub fn is_done(&self) -> bool {
        self.chain.as_ref().is_none_or(|c| c.is_done()) && self.cursor >= self.deck.len()
    }

    fn deck_sample(&self, at: usize) -> f32 {
        let s = self.deck[at];
        if self.chain.is_none() {
            let frame = at / self.channels;
            s * (1.0 - frame as f32 / self.fade_frames.max(1) as f32).max(0.0)
        } else {
            s
        }
    }

    pub fn mix_into(&mut self, buf: PcmBuffer) -> PcmBuffer {
        self.int = matches!(buf, PcmBuffer::I32(_));
        if self.is_done() {
            return buf;
        }
        let mut x: Vec<f64> = Vec::with_capacity(buf.len());
        extend_normalized(&mut x, &buf);
        let mut y: Vec<f32> = x.iter().map(|&s| s as f32).collect();
        if let Some(chain) = self.chain.as_mut() {
            chain.process(&mut y);
        }
        for s in y.iter_mut() {
            if self.cursor < self.deck.len() {
                *s = mix_sample(self.deck_sample(self.cursor), *s);
                self.cursor += 1;
            }
        }
        if self.int {
            PcmBuffer::I32(y.into_iter().map(|s| f64_to_i32(s as f64)).collect())
        } else {
            PcmBuffer::F32(y)
        }
    }

    /// The incoming track ended first: the rest of the deck, faded out.
    pub fn fade_out_remaining(mut self) -> PcmBuffer {
        let rest = self.deck.len().saturating_sub(self.cursor);
        let frames = (rest / self.channels).min(self.fade_frames.max(4800));
        let values: Vec<f64> = (0..frames * self.channels)
            .map(|i| {
                let g = 1.0 - (i / self.channels) as f64 / frames.max(1) as f64;
                self.deck_sample(self.cursor + i) as f64 * g
            })
            .collect();
        self.cursor = self.deck.len();
        if self.int {
            PcmBuffer::I32(values.into_iter().map(f64_to_i32).collect())
        } else {
            PcmBuffer::F32(values.into_iter().map(|v| v as f32).collect())
        }
    }
}
