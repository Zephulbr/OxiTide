//! What the analysis job and the measure cache learn from the engine's events: whether
//! something plays, when a track last started (or playback resumed, or a seek jumped), how
//! much of it is left, and the upcoming window of local tracks (V2-D28).
//!
//! The engine calls its listeners on its own threads (the playback worker among them), so
//! [`PlaybackWatch::on_event`] only records: one short lock, a few comparisons, the window
//! rebuilt only when the queue's revision, the current index or the repeat mode moved. No
//! database, no OS query, no allocation for a position tick.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use oxitide_audio::engine::EngineEvent;
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_core::TrackRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;

/// The local tracks after the current one that the window holds.
pub const WINDOW_AHEAD: usize = 4;
/// A position that differs from the expected one by more than this is a seek.
pub const SEEK_JUMP_MS: u64 = 2_500;

/// The playback facts at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Seen {
    pub playing: bool,
    /// Since the last track start, resume or seek.
    pub since_start: Option<Duration>,
    /// What is left of the playing track, extrapolated from the last position while it
    /// plays.
    pub remaining_ms: Option<u64>,
    pub current: Option<TrackRef>,
    /// The current track and the next [`WINDOW_AHEAD`] local tracks, as audio key ids.
    pub window: Arc<Vec<String>>,
}

/// What one event changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Change {
    /// The upcoming window has other tracks.
    pub window: bool,
    /// A track started, playback started or stopped, or a seek.
    pub playback: bool,
}

#[derive(Default)]
struct State {
    playing: bool,
    current: Option<TrackRef>,
    started: Option<Instant>,
    /// The last position and when it was reported.
    position: Option<(u64, Instant)>,
    duration_ms: u64,
    window_key: Option<(u64, Option<usize>, RepeatMode)>,
    window: Arc<Vec<String>>,
}

/// The observer. Cheap to share; every method takes one short lock.
#[derive(Default)]
pub struct PlaybackWatch {
    state: Mutex<State>,
}

impl PlaybackWatch {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Records one engine event seen at `now`.
    pub fn on_event(&self, event: &EngineEvent, now: Instant) -> Change {
        let mut state = self.lock();
        let mut change = Change::default();
        match event {
            EngineEvent::State(snapshot) => {
                let track = snapshot.current.as_ref().map(|item| &item.track_id);
                if track != state.current.as_ref() {
                    state.current = track.cloned();
                    state.started = Some(now);
                    state.position = None;
                    change.playback = true;
                }
                if snapshot.playing != state.playing {
                    state.playing = snapshot.playing;
                    if snapshot.playing {
                        state.started = Some(now);
                    }
                    change.playback = true;
                }
                if state.current.is_some() {
                    change.playback |=
                        note_position(&mut state, snapshot.position_ms, snapshot.duration_ms, now);
                }
                let key = (snapshot.queue_rev, snapshot.current_index, snapshot.repeat);
                if state.window_key != Some(key) {
                    state.window_key = Some(key);
                    let window = window(&snapshot.queue, snapshot.current_index, snapshot.repeat);
                    if *state.window != window {
                        state.window = Arc::new(window);
                        change.window = true;
                    }
                }
            }
            EngineEvent::NowPlaying(item) => {
                let track = item.as_ref().map(|item| &item.track_id);
                if track != state.current.as_ref() {
                    state.current = track.cloned();
                    state.started = Some(now);
                    state.position = None;
                    change.playback = true;
                }
            }
            EngineEvent::Position {
                position_ms,
                duration_ms,
                ..
            } => {
                change.playback |= note_position(&mut state, *position_ms, *duration_ms, now);
            }
            EngineEvent::Beat(_) | EngineEvent::Error { .. } => {}
        }
        change
    }

    /// The facts at `now`.
    pub fn seen(&self, now: Instant) -> Seen {
        let state = self.lock();
        let remaining_ms = state.position.and_then(|(position, at)| {
            if state.duration_ms == 0 {
                return None;
            }
            let elapsed = if state.playing {
                millis(now.saturating_duration_since(at))
            } else {
                0
            };
            Some(
                state
                    .duration_ms
                    .saturating_sub(position.saturating_add(elapsed)),
            )
        });
        Seen {
            playing: state.playing,
            since_start: state
                .started
                .map(|started| now.saturating_duration_since(started)),
            remaining_ms,
            current: state.current.clone(),
            window: Arc::clone(&state.window),
        }
    }

    /// The window as it stands.
    pub fn window(&self) -> Arc<Vec<String>> {
        Arc::clone(&self.lock().window)
    }
}

/// Records a position; a jump from where playback should be is a seek (returns `true`).
fn note_position(state: &mut State, position_ms: u64, duration_ms: u64, now: Instant) -> bool {
    let seek = match state.position {
        Some((last, at)) => {
            let elapsed = if state.playing {
                millis(now.saturating_duration_since(at))
            } else {
                0
            };
            let expected = last.saturating_add(elapsed);
            position_ms.abs_diff(expected) > SEEK_JUMP_MS
        }
        None => false,
    };
    if seek {
        state.started = Some(now);
    }
    state.position = Some((position_ms, now));
    state.duration_ms = duration_ms;
    seek
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The current track and what plays after it, as the queue picks it (`Queue::peek_next_index`:
/// the next item, back to the first with repeat all, the same one with repeat one; shuffle
/// reorders the items themselves), kept to local tracks: their audio key ids, at most
/// [`WINDOW_AHEAD`] after the current one, each once.
pub fn window(queue: &[QueueItem], current: Option<usize>, repeat: RepeatMode) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(current) = current.filter(|&index| index < queue.len()) else {
        return out;
    };
    let push = |item: &QueueItem, out: &mut Vec<String>| {
        if item.track_id.is_source(LOCAL_SOURCE_KEY) {
            let id = item.track_id.id().to_owned();
            if !out.contains(&id) {
                out.push(id);
            }
        }
    };
    push(&queue[current], &mut out);
    if repeat == RepeatMode::One {
        return out;
    }
    let mut ahead = 0;
    let mut index = current;
    // At most one lap: with repeat all the walk comes back round to the current item.
    for _ in 1..queue.len() {
        index += 1;
        if index >= queue.len() {
            if repeat != RepeatMode::All {
                break;
            }
            index = 0;
        }
        if queue[index].track_id.is_source(LOCAL_SOURCE_KEY) {
            ahead += 1;
            push(&queue[index], &mut out);
            if ahead >= WINDOW_AHEAD {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_audio::engine::PlaybackState;

    fn item(track: &str) -> QueueItem {
        QueueItem {
            track_id: TrackRef::parse(track).unwrap(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            duration_secs: 0,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    fn queue(tracks: &[&str]) -> Vec<QueueItem> {
        tracks.iter().map(|track| item(track)).collect()
    }

    #[test]
    fn the_window_is_the_current_track_and_the_next_local_ones_as_the_queue_plays_them() {
        let q = queue(&[
            "local:a", "tidal:1", "local:b", "local:c", "local:d", "local:e", "local:f",
        ]);
        assert_eq!(
            window(&q, Some(0), RepeatMode::Off),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(window(&q, Some(4), RepeatMode::Off), ["d", "e", "f"]);
        // Repeat all wraps round to the start, once.
        assert_eq!(
            window(&q, Some(5), RepeatMode::All),
            ["e", "f", "a", "b", "c"]
        );
        // Repeat one plays the same track again.
        assert_eq!(window(&q, Some(2), RepeatMode::One), ["b"]);
        // A TIDAL current track is not in it, the local ones after it are.
        assert_eq!(window(&q, Some(1), RepeatMode::Off), ["b", "c", "d", "e"]);
        assert!(window(&q, None, RepeatMode::Off).is_empty());
        assert!(window(&q, Some(99), RepeatMode::Off).is_empty());
        // A track queued twice is named once.
        let twice = queue(&["local:a", "local:a", "local:b"]);
        assert_eq!(window(&twice, Some(0), RepeatMode::All), ["a", "b"]);
    }

    fn state(items: &[QueueItem], index: usize, playing: bool, position_ms: u64) -> EngineEvent {
        let state = PlaybackState {
            playing,
            position_ms,
            duration_ms: 200_000,
            queue_rev: 7,
            repeat: RepeatMode::Off,
            ..crate::remote::events::tests::playback(items.to_vec(), Some(index))
        };
        EngineEvent::State(state)
    }

    fn position(position_ms: u64) -> EngineEvent {
        EngineEvent::Position {
            position_ms,
            duration_ms: 200_000,
            lead_ms: 0,
        }
    }

    #[test]
    fn a_start_a_resume_and_a_seek_restart_the_settle_but_a_steady_tick_does_not() {
        let watch = PlaybackWatch::default();
        let items = queue(&["local:a", "local:b"]);
        let t0 = Instant::now();
        let change = watch.on_event(&state(&items, 0, true, 0), t0);
        assert!(change.playback && change.window);
        assert_eq!(*watch.window(), ["a", "b"]);
        assert_eq!(
            watch.seen(t0 + Duration::from_secs(3)).since_start,
            Some(Duration::from_secs(3))
        );

        // Steady ticks: 1 s apart, 1 s further.
        let t1 = t0 + Duration::from_secs(1);
        assert!(!watch.on_event(&position(1_000), t1).playback);
        let t2 = t0 + Duration::from_secs(2);
        assert!(!watch.on_event(&position(2_000), t2).playback);
        let seen = watch.seen(t2 + Duration::from_millis(500));
        assert_eq!(
            seen.remaining_ms,
            Some(200_000 - 2_500),
            "extrapolated while playing"
        );
        assert_eq!(seen.since_start, Some(Duration::from_millis(2_500)));

        // A seek forward.
        let t3 = t0 + Duration::from_secs(3);
        assert!(watch.on_event(&position(90_000), t3).playback);
        assert_eq!(watch.seen(t3).since_start, Some(Duration::ZERO));

        // Paused, then resumed: the resume counts as a start.
        let t4 = t0 + Duration::from_secs(20);
        assert!(
            watch
                .on_event(&state(&items, 0, false, 107_000), t4)
                .playback
        );
        assert!(!watch.seen(t4).playing);
        let paused_left = watch.seen(t4 + Duration::from_secs(60)).remaining_ms;
        assert_eq!(
            paused_left,
            Some(93_000),
            "paused, the position does not move"
        );
        let t5 = t0 + Duration::from_secs(90);
        assert!(
            watch
                .on_event(&state(&items, 0, true, 107_000), t5)
                .playback
        );
        assert_eq!(watch.seen(t5).since_start, Some(Duration::ZERO));

        // The next track.
        let t6 = t0 + Duration::from_secs(100);
        let change = watch.on_event(&state(&items, 1, true, 0), t6);
        assert!(change.playback && change.window);
        assert_eq!(*watch.window(), ["b"]);
        assert_eq!(
            watch.seen(t6).current,
            Some(TrackRef::parse("local:b").unwrap())
        );
    }

    #[test]
    fn an_unchanged_queue_keeps_its_window_and_reports_no_change() {
        let watch = PlaybackWatch::default();
        let items = queue(&["local:a", "local:b"]);
        let t0 = Instant::now();
        watch.on_event(&state(&items, 0, true, 0), t0);
        let before = watch.window();
        let again = watch.on_event(
            &state(&items, 0, true, 500),
            t0 + Duration::from_millis(500),
        );
        assert_eq!(again, Change::default());
        assert!(Arc::ptr_eq(&before, &watch.window()), "not rebuilt");
    }
}
