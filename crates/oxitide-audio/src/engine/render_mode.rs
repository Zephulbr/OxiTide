//! The engine's renderer mode (casting, TC-D5 / TC-D13; spec §5.2–§5.4).
//!
//! `Engine::start_render` hands the queue to a [`Renderer`]: the local
//! session stops, the worker releases the output and idles, and the cast's
//! own thread (`oxitide-cast-reports`) applies the renderer's reports.
//! Commands keep their meaning but go
//! to the renderer, resolved by the engine's own rules (Next / Previous /
//! repeat, Local items skipped); every queue edit is passed on with its
//! revision. `Engine::stop_render` hands back, paused on the device's item at
//! its progress.
//!
//! Locks: `render` is taken first, then `playback_lock` / `queue` as the
//! local paths take them; `cast_view` is a leaf. Renderer calls are made
//! under `render` (the trait asks for non-blocking calls), so they arrive in
//! the order of the state changes; events are emitted after it is released.

use super::*;
use crate::render::{
    is_castable, CastError, Handback, Msg, RenderItem, RenderQueue, RenderReport, Renderer,
    ReportReceiver, Waker,
};

/// Device volume changes go out at most this often (spec §5.4).
const VOLUME_INTERVAL: Duration = Duration::from_millis(100);
/// The sleep fade's step on the device (the brief: at most every 100 ms).
const FADE_STEP: Duration = Duration::from_millis(100);
/// `Position` events while playing, as the local worker paces them.
const POSITION_INTERVAL: Duration = Duration::from_millis(500);

/// Tells one cast's report loop from the next.
static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);

/// What `build_state` shows while casting.
pub(super) struct CastView {
    info: CastInfo,
    buffering: bool,
    /// The device's volume as last reported (or set); the PC's own volume
    /// stays in the queue and `Inner::volume` for the handback.
    volume: f32,
}

impl CastView {
    /// The local state with the cast's view laid over it.
    pub(super) fn apply(&self, mut state: PlaybackState) -> PlaybackState {
        state.cast = Some(Box::new(self.info.clone()));
        state.buffering = self.buffering;
        state.volume = self.volume;
        state.volume_fixed = false;
        state.stream = None;
        state.bit_perfect = false;
        state.bit_perfect_notice = None;
        state.dsp_active = false;
        state.dsp_stages = Vec::new();
        state
    }
}

/// A sleep-timer fade on the device.
struct Fade {
    started: Instant,
    duration: Duration,
    base: f32,
    /// When the last step went out.
    stepped: Option<Instant>,
}

pub(super) struct RenderState {
    renderer: Arc<dyn Renderer>,
    info: CastInfo,
    epoch: u64,
    /// Taken by the report loop.
    reports: Option<ReportReceiver>,
    /// The report loop runs on the cast's own thread; false when that thread
    /// could not start, and the worker runs it.
    own_thread: bool,
    waker: Waker,
    /// The queue revision the renderer last saw.
    sent_rev: u64,
    last_position: Option<Instant>,
    volume_sent: Option<Instant>,
    /// A volume change waiting for `VOLUME_INTERVAL` to pass.
    volume_pending: Option<f32>,
    fade: Option<Fade>,
}

impl RenderState {
    /// When the report loop must wake by itself: the next fade step or a
    /// held-back volume change. `None` waits for a report or a command.
    fn deadline(&self) -> Option<Instant> {
        let now = Instant::now();
        let fade = self.fade.as_ref().map(|fade| {
            let step = fade.stepped.map_or(now, |at| at + FADE_STEP);
            step.min(fade.started + fade.duration)
        });
        let volume = self
            .volume_pending
            .map(|_| self.volume_sent.map_or(now, |at| at + VOLUME_INTERVAL));
        match (fade, volume) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Pass the queue on when its revision moved since the renderer saw it.
    fn sync_queue(&mut self, q: &Queue) {
        if q.rev() != self.sent_rev {
            self.sent_rev = q.rev();
            self.renderer.queue_changed(&render_queue(q));
        }
    }

    /// Set the device's volume now, or once `VOLUME_INTERVAL` has passed
    /// since the last change.
    fn send_volume(&mut self, level: f32) {
        if self
            .volume_sent
            .is_none_or(|at| at.elapsed() >= VOLUME_INTERVAL)
        {
            self.renderer.set_volume(level);
            self.volume_sent = Some(Instant::now());
            self.volume_pending = None;
        } else {
            self.volume_pending = Some(level);
            self.waker.wake();
        }
    }

    /// End a sleep fade; `restore` puts the device's volume back.
    fn cancel_fade(&mut self, restore: bool) {
        if let Some(fade) = self.fade.take() {
            if restore {
                self.renderer.set_volume(fade.base);
                self.volume_sent = Some(Instant::now());
            }
        }
    }
}

/// How `route_to_renderer` dealt with a command. A return value moved once,
/// so the unboxed command costs nothing on the local path.
#[allow(clippy::large_enum_variant)]
pub(super) enum Routed {
    /// Done in renderer mode; the queue's context afterwards.
    Done(u64),
    /// Not casting: run it locally.
    Local(EngineCmd),
}

/// An event to emit once the locks are released; `State` is built then.
/// Never holds a `State` event itself (hence the size lint's allowance), and
/// a command queues two or three of these.
#[allow(clippy::large_enum_variant)]
enum Out {
    Event(EngineEvent),
    State,
}

fn flush(inner: &Arc<Inner>, out: Vec<Out>) {
    for out in out {
        match out {
            Out::Event(event) => emit(inner, event),
            Out::State => emit(inner, EngineEvent::State(build_state(inner))),
        }
    }
}

fn render_queue(q: &Queue) -> RenderQueue {
    RenderQueue {
        items: q.shared_items(),
        rev: q.rev(),
        current: q.current_index(),
    }
}

fn render_item(q: &Queue, index: usize) -> Option<RenderItem> {
    q.items().get(index).map(|item| RenderItem {
        index,
        rev: q.rev(),
        track_id: item.track_id.clone(),
    })
}

/// The engine index a renderer names: exact at the current revision, else
/// the same track nearest the index it had.
fn resolve(q: &Queue, item: &RenderItem) -> Option<usize> {
    let items = q.items();
    if item.rev == q.rev()
        && items
            .get(item.index)
            .is_some_and(|i| same_track(&i.track_id, &item.track_id))
    {
        return Some(item.index);
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, i)| same_track(&i.track_id, &item.track_id))
        .min_by_key(|(index, _)| index.abs_diff(item.index))
        .map(|(index, _)| index)
}

/// Where a cast starts: the current item, else the next castable one, from
/// the top again if none follows (TC-D4: any TIDAL item makes a queue
/// castable). `None` for a queue with no TIDAL item.
fn cast_start(q: &Queue) -> Option<usize> {
    let items = q.items();
    let from = q.current_index().unwrap_or(0).min(items.len());
    (from..items.len())
        .chain(0..from)
        .find(|&index| is_castable(&items[index]))
}

/// The queue moved by repeating `step` (`Queue::next` / `Queue::prev`, so
/// repeat, wraps and shuffle passes follow the local rules) until a castable
/// item is current; with `from_current` a castable current item is taken as
/// it is. Works on a copy: `None` (the steps ran out) leaves `q` untouched.
fn step_to_castable(q: &Queue, from_current: bool, step: fn(&mut Queue) -> bool) -> Option<Queue> {
    let mut trial = q.clone();
    if from_current && trial.current().is_some_and(is_castable) {
        return Some(trial);
    }
    for _ in 0..=trial.items().len() {
        if !step(&mut trial) {
            return None;
        }
        if trial.current().is_some_and(is_castable) {
            return Some(trial);
        }
    }
    None
}

fn set_position(inner: &Inner, q: &Queue, position_ms: u64) {
    inner.position_ms.store(position_ms, Ordering::SeqCst);
    *inner.position_track.lock().unwrap() = q.current().map(|item| item.track_id.clone());
}

fn set_shown_volume(inner: &Inner, volume: f32) {
    if let Some(view) = inner.cast_view.lock().unwrap().as_mut() {
        view.volume = volume;
    }
}

fn shown_volume(inner: &Inner) -> f32 {
    inner
        .cast_view
        .lock()
        .unwrap()
        .as_ref()
        .map_or(1.0, |view| view.volume)
}

/// Play the queue's current item from its start on the device (a user's
/// skip or a new play); a paused queue starts playing, as a local skip does.
fn select_current(inner: &Inner, state: &RenderState, q: &mut Queue, was_playing: bool) {
    let Some(item) = q.current_index().and_then(|index| render_item(q, index)) else {
        return;
    };
    state.renderer.select(&item);
    if !was_playing {
        state.renderer.play();
    }
    q.resume();
    inner.ended.store(false, Ordering::SeqCst);
    set_position(inner, q, 0);
}

impl Engine {
    /// Cast: hand the queue to `renderer` (TC-D13's handover). The local
    /// session stops at once and the worker releases the output; the
    /// renderer loads the queue from the current item (the next TIDAL item
    /// when it is Local) at the current position, playing if the PC was.
    /// `reports` is the receiving end of the renderer's report channel.
    /// A queue without a TIDAL item is refused (`CastError::NothingToCast`)
    /// and stays local, as does a second cast (`AlreadyCasting`).
    pub fn start_render(
        &self,
        renderer: Arc<dyn Renderer>,
        info: CastInfo,
        reports: ReportReceiver,
    ) -> Result<()> {
        self.start_render_with(renderer, info, reports, None)
    }

    /// `start_render`, with `play` deciding whether the device plays after the
    /// load (`None`: as the PC does). A switch from one device to another
    /// (T66) hands back paused, so the PC plays nothing in between, and loads
    /// the next device playing if the last one was (`stop_render`'s answer).
    pub fn start_render_with(
        &self,
        renderer: Arc<dyn Renderer>,
        info: CastInfo,
        reports: ReportReceiver,
        play: Option<bool>,
    ) -> Result<()> {
        let inner = &self.inner;
        let mut out = Vec::new();
        {
            let mut render = inner.render.lock().unwrap();
            if render.is_some() {
                return Err(CastError::AlreadyCasting.into());
            }
            if cast_start(&inner.queue.lock().unwrap()).is_none() {
                return Err(CastError::NothingToCast.into());
            }
            // A sleep fade on the PC ends here; its volume is the one handed
            // back.
            self.cancel_fade();
            let _guard = inner.playback_lock.lock().unwrap();
            let mut q = inner.queue.lock().unwrap();
            let Some(start) = cast_start(&q) else {
                return Err(CastError::NothingToCast.into());
            };
            let was_playing = play.unwrap_or_else(|| q.is_playing());
            let moved = q.current_index() != Some(start);
            let belongs = !moved
                && inner
                    .position_track
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|track| same_track(track, &q.items()[start].track_id));
            // A queue that ended starts its last item over, as a local play
            // after the end does.
            let position = if belongs && !inner.ended.load(Ordering::SeqCst) {
                inner.position_ms.load(Ordering::SeqCst)
            } else {
                0
            };
            if moved {
                q.follow(start);
            }
            *inner.seek_target.lock().unwrap() = None;
            inner.reconnect.lock().unwrap().take();
            inner.stream_stalled.store(false, Ordering::SeqCst);
            *inner.stream_meta.lock().unwrap() = None;
            inner.dsp_stages.lock().unwrap().clear();
            set_position(inner, &q, position);
            let snapshot = render_queue(&q);
            let repeat = q.repeat();
            let item = q.current().cloned();
            *inner.cast_view.lock().unwrap() = Some(CastView {
                info: info.clone(),
                buffering: false,
                // Until the device reports its own.
                volume: q.volume(),
            });
            // Under the queue lock, which the worker reads it with.
            inner.rendering.store(true, Ordering::SeqCst);
            drop(q);
            // Ends the running session (playing, paused or waiting).
            inner.generation.fetch_add(1, Ordering::SeqCst);
            renderer.load(&snapshot, start, position, was_playing);
            renderer.set_repeat(repeat);
            let epoch = NEXT_EPOCH.fetch_add(1, Ordering::SeqCst);
            // Started under the lock: it takes the reports once this is stored.
            let own_thread = spawn_report_loop(inner, epoch);
            *render = Some(RenderState {
                renderer,
                info: info.clone(),
                epoch,
                waker: reports.waker(),
                reports: Some(reports),
                own_thread,
                sent_rev: snapshot.rev,
                last_position: None,
                volume_sent: None,
                volume_pending: None,
                fade: None,
            });
            if moved {
                out.push(Out::Event(EngineEvent::NowPlaying(item)));
            }
            out.push(Out::State);
        }
        inner.notify_worker();
        tracing::info!("casting to {}", info.device_name);
        flush(inner, out);
        Ok(())
    }

    /// End the cast (TC-D13's handback): `Renderer::stop(keep_playing)`, then
    /// the engine stays **paused** on the item and at the progress it
    /// returns (else on its own last known ones), with the PC's volume; Play
    /// resumes there from the PC. Also the path for a `Lost` the app ends.
    /// Returns whether the device was playing at the handback (an ended queue
    /// was not), for a caller that moves playback on (to another device, or
    /// to the PC).
    pub fn stop_render(&self, keep_playing: bool) -> Result<bool> {
        let inner = &self.inner;
        let mut out = Vec::new();
        let was_playing;
        let state = {
            let mut render = inner.render.lock().unwrap();
            let Some(mut state) = render.take() else {
                return Err(CastError::NotCasting.into());
            };
            if state.fade.is_some() {
                state.cancel_fade(true);
            } else if let Some(level) = state.volume_pending.take() {
                if keep_playing {
                    state.renderer.set_volume(level);
                }
            }
            let handback: Option<Handback> = state.renderer.stop(keep_playing);
            let _guard = inner.playback_lock.lock().unwrap();
            let mut q = inner.queue.lock().unwrap();
            was_playing = q.is_playing() && !inner.ended.load(Ordering::SeqCst);
            let before = q.current_index();
            let mut position = inner.position_ms.load(Ordering::SeqCst);
            if let Some(handback) = handback {
                if let Some(index) = resolve(&q, &handback.item) {
                    q.follow(index);
                    position = handback.progress_ms;
                }
            }
            let item = q.current().cloned();
            let position = match &item {
                Some(item) if seek_in_range(item, position) => position,
                _ => 0,
            };
            q.stop();
            inner.paused.store(true, Ordering::SeqCst);
            set_position(inner, &q, position);
            // Play resumes there, as after a restored session; a queue that
            // ended starts its last item over instead.
            *inner.seek_target.lock().unwrap() = item
                .as_ref()
                .filter(|_| !inner.ended.load(Ordering::SeqCst))
                .map(|item| PendingSeek {
                    track_id: item.track_id.clone(),
                    position_ms: position,
                    auto_start: false,
                });
            inner.rendering.store(false, Ordering::SeqCst);
            *inner.cast_view.lock().unwrap() = None;
            if q.current_index() != before {
                out.push(Out::Event(EngineEvent::NowPlaying(item)));
            }
            out.push(Out::State);
            state.waker.wake();
            state
        };
        inner.notify_worker();
        tracing::info!("cast to {} ended", state.info.device_name);
        // The renderer is dropped outside the engine's locks.
        drop(state);
        flush(inner, out);
        Ok(was_playing)
    }

    /// Run `cmd` on the renderer while casting; `Routed::Local` otherwise.
    pub(super) fn route_to_renderer(&self, cmd: EngineCmd) -> Result<Routed> {
        if !self.inner.rendering.load(Ordering::SeqCst) {
            return Ok(Routed::Local(cmd));
        }
        let mut out = Vec::new();
        let context = {
            let mut render = self.inner.render.lock().unwrap();
            let Some(state) = render.as_mut() else {
                return Ok(Routed::Local(cmd));
            };
            command(&self.inner, state, cmd, &mut out)
        };
        flush(&self.inner, out);
        Ok(Routed::Done(context))
    }

    /// `extend_context` while casting: `Ok(applied)`; `Err` hands the
    /// arguments back to run locally.
    pub(super) fn route_extend_context(
        &self,
        items: Vec<QueueItem>,
        context: u64,
    ) -> std::result::Result<bool, (Vec<QueueItem>, u64)> {
        if !self.inner.rendering.load(Ordering::SeqCst) {
            return Err((items, context));
        }
        let mut render = self.inner.render.lock().unwrap();
        let Some(state) = render.as_mut() else {
            return Err((items, context));
        };
        let applied = {
            let mut q = self.inner.queue.lock().unwrap();
            let applied = q.extend_context(items, context);
            state.sync_queue(&q);
            applied
        };
        drop(render);
        if applied {
            self.emit(EngineEvent::State(self.state()));
        }
        Ok(applied)
    }

    /// Edit the queue outside an `EngineCmd`; while casting the renderer is
    /// given the result. Holding the render lock keeps a cast from starting or
    /// ending half-way through.
    pub(super) fn edit_queue<T>(&self, edit: impl FnOnce(&mut Queue) -> T) -> T {
        let mut render = self.inner.render.lock().unwrap();
        let mut q = self.inner.queue.lock().unwrap();
        let out = edit(&mut q);
        if let Some(state) = render.as_mut() {
            state.sync_queue(&q);
        }
        out
    }
}

/// One command in renderer mode; returns the queue's context afterwards.
fn command(inner: &Arc<Inner>, state: &mut RenderState, cmd: EngineCmd, out: &mut Vec<Out>) -> u64 {
    let mut q = inner.queue.lock().unwrap();
    match cmd {
        EngineCmd::PlayTracks { .. }
        | EngineCmd::PlayContext { .. }
        | EngineCmd::PlayShuffled { .. } => {
            state.cancel_fade(true);
            // The device is told to play only when it was not already.
            let was_playing = q.is_playing() && !inner.ended.load(Ordering::SeqCst);
            match cmd {
                EngineCmd::PlayTracks { items, start } => q.play_context(items, start),
                EngineCmd::PlayContext { items, start } => q.play_new_context(items, start),
                EngineCmd::PlayShuffled { items } => q.play_context_shuffled(items),
                _ => unreachable!("matched above"),
            }
            inner.ended.store(false, Ordering::SeqCst);
            match step_to_castable(&q, true, Queue::next) {
                Some(moved) => *q = moved,
                None => q.stop(),
            }
            state.sync_queue(&q);
            if q.is_playing() {
                // A play (a new list or a queue click) plays from the top.
                select_current(inner, state, &mut q, was_playing);
            } else {
                // Nothing the device can play (an all-Local list).
                state.renderer.pause();
                set_position(inner, &q, 0);
            }
            out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
            out.push(Out::State);
        }
        EngineCmd::RestoreSession {
            items,
            start,
            position_ms,
            shuffle,
            repeat,
        } => {
            // A restore replaces the queue paused; the device pauses with it.
            state.cancel_fade(true);
            q.restore(items, start, shuffle, repeat);
            inner.ended.store(false, Ordering::SeqCst);
            state.sync_queue(&q);
            state.renderer.set_repeat(repeat);
            state.renderer.pause();
            let position = match q.current() {
                Some(item) if seek_in_range(item, position_ms) => position_ms,
                _ => 0,
            };
            set_position(inner, &q, position);
            out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
            out.push(Out::State);
        }
        EngineCmd::PlayPause => {
            state.cancel_fade(true);
            if q.current().is_some() {
                if q.is_playing() {
                    state.renderer.pause();
                    q.stop();
                } else {
                    resume(inner, state, &mut q, out);
                }
            }
            out.push(Out::State);
        }
        EngineCmd::Retry => {
            if q.current().is_some() && !q.is_playing() {
                resume(inner, state, &mut q, out);
            }
            out.push(Out::State);
        }
        EngineCmd::Next => {
            let was_playing = q.is_playing();
            if q.current().is_some() {
                match step_to_castable(&q, false, Queue::next) {
                    Some(moved) => {
                        *q = moved;
                        state.sync_queue(&q);
                        select_current(inner, state, &mut q, was_playing);
                        out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
                    }
                    // The end with repeat off: stop, as a local Next does.
                    None => {
                        if was_playing {
                            state.renderer.pause();
                        }
                        q.stop();
                    }
                }
            }
            out.push(Out::State);
        }
        EngineCmd::Prev => {
            let was_playing = q.is_playing();
            let position = inner.position_ms.load(Ordering::SeqCst);
            if q.current().is_some_and(is_castable) && position > PREV_RESTART_MS {
                select_current(inner, state, &mut q, was_playing);
            } else if let Some(moved) = step_to_castable(&q, false, Queue::prev) {
                *q = moved;
                state.sync_queue(&q);
                select_current(inner, state, &mut q, was_playing);
                out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
            }
            out.push(Out::State);
        }
        EngineCmd::Seek(ms) => {
            if let Some(item) = q
                .current()
                .filter(|item| is_castable(item) && seek_in_range(item, ms))
                .cloned()
            {
                state.renderer.seek(ms);
                inner.position_ms.store(ms, Ordering::SeqCst);
                *inner.position_track.lock().unwrap() = Some(item.track_id);
                inner.ended.store(false, Ordering::SeqCst);
            }
            out.push(Out::State);
        }
        EngineCmd::SetVolume(level) => {
            if level.is_finite() {
                let level = level.clamp(0.0, 1.0);
                // The new level replaces a sleep fade.
                state.cancel_fade(false);
                set_shown_volume(inner, level);
                state.send_volume(level);
            }
            out.push(Out::State);
        }
        EngineCmd::SetShuffle(on) => {
            q.set_shuffle(on);
            state.sync_queue(&q);
            out.push(Out::State);
        }
        EngineCmd::SetRepeat(mode) => {
            q.set_repeat(mode);
            state.renderer.set_repeat(mode);
            state.sync_queue(&q);
            out.push(Out::State);
        }
        EngineCmd::Reorder { from, to } => {
            q.reorder(from, to);
            state.sync_queue(&q);
            out.push(Out::State);
        }
        EngineCmd::Remove(index) => {
            q.remove(index);
            state.sync_queue(&q);
            out.push(Out::State);
        }
        EngineCmd::ExtendContext { items, context } => {
            if q.extend_context(items, context) {
                state.sync_queue(&q);
                out.push(Out::State);
            }
        }
        EngineCmd::Enqueue { items } => {
            if !items.is_empty() {
                q.push(items);
                state.sync_queue(&q);
                out.push(Out::State);
            }
        }
        EngineCmd::EnqueueNext { items } => {
            if !items.is_empty() {
                q.insert_next(items);
                state.sync_queue(&q);
                out.push(Out::State);
            }
        }
        EngineCmd::EnqueueAt { index, items } => {
            if !items.is_empty() {
                q.insert_at(index, items);
                state.sync_queue(&q);
                out.push(Out::State);
            }
        }
        EngineCmd::Clear => {
            state.cancel_fade(true);
            q.clear();
            inner.ended.store(false, Ordering::SeqCst);
            state.sync_queue(&q);
            state.renderer.pause();
            set_position(inner, &q, 0);
            out.push(Out::Event(EngineEvent::NowPlaying(None)));
            out.push(Out::State);
        }
        EngineCmd::FadeAndPause { duration_ms } => {
            if q.is_playing() {
                let base = shown_volume(inner);
                if duration_ms == 0 || base <= 0.0 {
                    state.renderer.pause();
                    q.stop();
                } else {
                    state.fade = Some(Fade {
                        started: Instant::now(),
                        duration: Duration::from_millis(duration_ms),
                        base,
                        stepped: None,
                    });
                    state.waker.wake();
                }
            }
            out.push(Out::State);
        }
    }
    q.context()
}

/// Play a paused queue on the device: where it is, or its item from the
/// start after the queue ended (a local play after the end restarts the last
/// track), or the next castable item when the current one is Local.
fn resume(inner: &Arc<Inner>, state: &mut RenderState, q: &mut Queue, out: &mut Vec<Out>) {
    let ended = inner.ended.load(Ordering::SeqCst);
    if !ended && q.current().is_some_and(is_castable) {
        state.renderer.play();
        q.resume();
        return;
    }
    let Some(moved) = step_to_castable(q, true, Queue::next) else {
        return;
    };
    let before = q.current_index();
    *q = moved;
    state.sync_queue(q);
    select_current(inner, state, q, false);
    if q.current_index() != before {
        out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
    }
}

/// Wake the cast's report loop (shutdown).
pub(super) fn wake_report_loop(inner: &Inner) {
    if let Some(state) = inner.render.lock().unwrap().as_ref() {
        state.waker.wake();
    }
}

/// The cast's report loop on a thread of its own (`oxitide-cast-reports`).
///
/// Not the playback worker's: the worker may still be busy when a cast
/// starts (leaving a local session that had just started, releasing the
/// output), and the reports must not wait for it. The bench (2026-12-01): a
/// reattach right after Play on the PC never followed the device, while
/// commands, which run on their callers' threads, still reached it.
/// False when the thread could not start; the worker then runs the loop.
fn spawn_report_loop(inner: &Arc<Inner>, epoch: u64) -> bool {
    let inner = Arc::clone(inner);
    std::thread::Builder::new()
        .name("oxitide-cast-reports".into())
        .spawn(move || {
            if let Some((reports, _)) = take_reports(&inner, |state| state.epoch == epoch) {
                follow_reports(&inner, reports, epoch);
            }
        })
        .is_ok()
}

/// The worker's part while casting: the report loop of a cast whose own
/// thread could not start. False when there is none to run.
pub(super) fn run_report_loop(inner: &Arc<Inner>) -> bool {
    match take_reports(inner, |state| !state.own_thread) {
        Some((reports, epoch)) => {
            follow_reports(inner, reports, epoch);
            true
        }
        None => false,
    }
}

/// The running cast's receiver and epoch, if `wanted` and not taken yet.
fn take_reports(
    inner: &Inner,
    wanted: impl FnOnce(&RenderState) -> bool,
) -> Option<(ReportReceiver, u64)> {
    let mut render = inner.render.lock().unwrap();
    let state = render.as_mut().filter(|state| wanted(state))?;
    Some((state.reports.take()?, state.epoch))
}

/// Apply the renderer's reports and run the sleep fade until cast `epoch`
/// ends or the engine shuts down. Waits without a timeout unless a fade step
/// or a held-back volume change is due, so a paused cast costs no wake-ups.
fn follow_reports(inner: &Arc<Inner>, reports: ReportReceiver, epoch: u64) {
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let deadline = match inner.render.lock().unwrap().as_ref() {
            Some(state) if state.epoch == epoch => state.deadline(),
            _ => return,
        };
        let msg = reports.recv(deadline.map(|at| at.saturating_duration_since(Instant::now())));
        let mut out = Vec::new();
        {
            let mut render = inner.render.lock().unwrap();
            let Some(state) = render.as_mut().filter(|state| state.epoch == epoch) else {
                return;
            };
            match msg {
                Msg::Report(report) => apply_report(inner, state, report, &mut out),
                Msg::Closed => apply_report(inner, state, RenderReport::Lost, &mut out),
                Msg::Wake => {}
            }
            tick(inner, state, &mut out);
        }
        flush(inner, out);
    }
}

fn apply_report(
    inner: &Arc<Inner>,
    state: &mut RenderState,
    report: RenderReport,
    out: &mut Vec<Out>,
) {
    match report {
        RenderReport::Status {
            playing,
            buffering,
            progress_ms,
            duration_ms,
        } => {
            let mut q = inner.queue.lock().unwrap();
            let playing = playing && q.current().is_some();
            let was_playing = q.is_playing();
            if playing {
                q.resume();
                inner.ended.store(false, Ordering::SeqCst);
            } else {
                q.stop();
            }
            let previous = inner.position_ms.swap(progress_ms, Ordering::SeqCst);
            *inner.position_track.lock().unwrap() = q.current().map(|item| item.track_id.clone());
            let item_ms = q
                .current()
                .map_or(0, |item| u64::from(item.duration_secs) * 1000);
            drop(q);
            let was_buffering = {
                let mut view = inner.cast_view.lock().unwrap();
                view.as_mut()
                    .map(|view| std::mem::replace(&mut view.buffering, buffering))
                    .unwrap_or(buffering)
            };
            if playing != was_playing
                || buffering != was_buffering
                || (!playing && previous != progress_ms)
            {
                out.push(Out::State);
            }
            if playing
                && state
                    .last_position
                    .is_none_or(|at| at.elapsed() >= POSITION_INTERVAL)
            {
                state.last_position = Some(Instant::now());
                out.push(Out::Event(EngineEvent::Position {
                    position_ms: progress_ms,
                    duration_ms: if item_ms > 0 { item_ms } else { duration_ms },
                    // Nothing is queued on the PC.
                    lead_ms: 0,
                }));
            }
        }
        RenderReport::Current(item) => {
            let mut q = inner.queue.lock().unwrap();
            let Some(index) = resolve(&q, &item) else {
                tracing::debug!("cast: the device's item is not in the queue");
                return;
            };
            if q.current_index() == Some(index) {
                // The same item again: a replay under repeat one, as a
                // local repeat-one end announces it.
                if q.repeat() == RepeatMode::One {
                    set_position(inner, &q, 0);
                    out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
                    out.push(Out::State);
                }
                return;
            }
            q.follow(index);
            inner.ended.store(false, Ordering::SeqCst);
            set_position(inner, &q, 0);
            // A shuffled Repeat All pass reorders on its last item.
            state.sync_queue(&q);
            out.push(Out::Event(EngineEvent::NowPlaying(q.current().cloned())));
            out.push(Out::State);
        }
        RenderReport::Volume(level) => {
            // A fade or a held-back change of ours is newer than the report.
            if !level.is_finite() || state.fade.is_some() || state.volume_pending.is_some() {
                return;
            }
            let level = level.clamp(0.0, 1.0);
            if (shown_volume(inner) - level).abs() > f32::EPSILON {
                set_shown_volume(inner, level);
                out.push(Out::State);
            }
        }
        RenderReport::Ended => {
            state.cancel_fade(true);
            inner.queue.lock().unwrap().stop();
            inner.ended.store(true, Ordering::SeqCst);
            out.push(Out::Event(EngineEvent::NowPlaying(None)));
            out.push(Out::State);
        }
        RenderReport::Error { code, message } => {
            out.push(Out::Event(EngineEvent::Error {
                code: format!("cast_{code}"),
                message,
            }));
        }
        RenderReport::Lost => {
            out.push(Out::Event(EngineEvent::Error {
                code: "cast_lost".into(),
                message: format!("lost connection to {}", state.info.device_name),
            }));
        }
    }
}

/// The report loop's timed work: the sleep fade's steps and its end, and a
/// held-back volume change.
fn tick(inner: &Arc<Inner>, state: &mut RenderState, out: &mut Vec<Out>) {
    if let Some(fade) = state.fade.as_mut() {
        let duration = fade.duration.as_secs_f32().max(0.001);
        let t = (fade.started.elapsed().as_secs_f32() / duration).min(1.0);
        if t >= 1.0 {
            // Silent now: pause, then put the volume back for the next play.
            let base = fade.base;
            state.fade = None;
            state.renderer.pause();
            state.renderer.set_volume(base);
            state.volume_sent = Some(Instant::now());
            inner.queue.lock().unwrap().stop();
            set_shown_volume(inner, base);
            out.push(Out::State);
        } else if fade.stepped.is_none_or(|at| at.elapsed() >= FADE_STEP) {
            state.renderer.set_volume(fade.base * (1.0 - t));
            let now = Instant::now();
            fade.stepped = Some(now);
            state.volume_sent = Some(now);
        }
    }
    if let Some(level) = state.volume_pending {
        if state
            .volume_sent
            .is_none_or(|at| at.elapsed() >= VOLUME_INTERVAL)
        {
            state.renderer.set_volume(level);
            state.volume_sent = Some(Instant::now());
            state.volume_pending = None;
        }
    }
}

#[cfg(test)]
mod tests;
