//! The sleep timer (v2.1, RM2-D28): one for the whole app, set from the PC or
//! from a phone, and it goes on when the window's page reloads or hides.
//!
//! It runs for some minutes or until the end of the track, then fades out and
//! pauses. Minutes run on the wall clock, so a PC that slept through the end
//! pauses as it wakes. The end of the track comes from the engine's events. A
//! queue that is over ends the timer. It is only in memory: a restart ends it.
//!
//! `Core` has the rules and no clock of its own; the rest wires it to the
//! engine, to the PC's page (`sleep_timer`) and to the phones.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_audio::engine::{EngineCmd, EngineEvent, PlaybackState};
use serde::Serialize;
use tauri::Manager;

use crate::state::AppState;

/// Event to the PC's page: the timer changed (payload [`SleepTimerDto`]).
pub const SLEEP_TIMER_EVENT: &str = "sleep_timer";
/// How long it fades before it pauses.
pub const FADE_MS: u64 = 5_000;
/// The longest timer, a day.
pub const MAX_MINUTES: u32 = 1_440;
/// The clock looks at least this often, so a PC that wakes up is noticed soon.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// The last position before the end lags the duration by up to a tick.
const LAST_TICK_MS: u64 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SleepMode {
    #[default]
    Off,
    Duration,
    EndOfTrack,
}

/// The timer as the PC's page and the phones see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepTimerDto {
    pub mode: SleepMode,
    /// What was chosen, while `mode` is `duration`.
    pub minutes: Option<u32>,
    /// What is left of it now. The reader counts down from when this arrives,
    /// so the two clocks never have to agree.
    pub left_ms: Option<u64>,
}

/// What to set the timer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepRequest {
    Off,
    Minutes(u32),
    EndOfTrack,
}

impl SleepRequest {
    /// `{ minutes }`, `{ endOfTrack: true }`, or neither for off.
    pub fn from_args(minutes: Option<u32>, end_of_track: Option<bool>) -> Result<Self, String> {
        match (minutes, end_of_track.unwrap_or(false)) {
            (None, false) => Ok(Self::Off),
            (None, true) => Ok(Self::EndOfTrack),
            (Some(_), true) => Err("either minutes or the end of the track".into()),
            (Some(minutes), false) if (1..=MAX_MINUTES).contains(&minutes) => {
                Ok(Self::Minutes(minutes))
            }
            (Some(_), false) => Err(format!("minutes must be 1 to {MAX_MINUTES}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Armed {
    #[default]
    Off,
    /// `ends_at` is on the wall clock, in ms.
    Duration {
        minutes: u32,
        ends_at: u64,
    },
    EndOfTrack,
}

/// What an event or the clock did to the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Nothing,
    /// It went off without a sound: the queue is over.
    Ended,
    /// It is time: fade out and pause.
    Fire,
}

/// What the last state said; a position alone does not say it.
#[derive(Debug, Clone, Copy, Default)]
struct Heard {
    playing: bool,
    ended: bool,
    queue_len: usize,
    crossfade_ms: u32,
}

#[derive(Debug, Default)]
struct Core {
    armed: Armed,
    heard: Heard,
    /// Which arming this is: a clock that belongs to an earlier one stops.
    run: u64,
}

impl Core {
    fn set(&mut self, request: SleepRequest, now: u64) -> u64 {
        self.run += 1;
        self.armed = match request {
            SleepRequest::Off => Armed::Off,
            SleepRequest::Minutes(minutes) => Armed::Duration {
                minutes,
                ends_at: now + u64::from(minutes) * 60_000,
            },
            SleepRequest::EndOfTrack => Armed::EndOfTrack,
        };
        self.run
    }

    fn dto(&self, now: u64) -> SleepTimerDto {
        match self.armed {
            Armed::Off => SleepTimerDto::default(),
            Armed::Duration { minutes, ends_at } => SleepTimerDto {
                mode: SleepMode::Duration,
                minutes: Some(minutes),
                left_ms: Some(ends_at.saturating_sub(now)),
            },
            Armed::EndOfTrack => SleepTimerDto {
                mode: SleepMode::EndOfTrack,
                ..SleepTimerDto::default()
            },
        }
    }

    /// The clock of arming `run` looks: how long until its end, `Some(0)` when
    /// it fired just now, `None` when that arming is over.
    fn look(&mut self, run: u64, now: u64) -> Option<u64> {
        let Armed::Duration { ends_at, .. } = self.armed else {
            return None;
        };
        if self.run != run {
            return None;
        }
        let left = ends_at.saturating_sub(now);
        if left == 0 {
            self.armed = Armed::Off;
        }
        Some(left)
    }

    fn on_event(&mut self, event: &EngineEvent) -> Step {
        match event {
            EngineEvent::State(state) => self.on_state(state),
            EngineEvent::Position {
                position_ms,
                duration_ms,
                ..
            } => self.observe(*position_ms, *duration_ms),
            _ => Step::Nothing,
        }
    }

    fn on_state(&mut self, state: &PlaybackState) -> Step {
        self.heard = Heard {
            playing: state.playing,
            ended: state.ended,
            queue_len: state.queue.len(),
            crossfade_ms: state.crossfade_ms,
        };
        self.observe(state.position_ms, state.duration_ms)
    }

    fn observe(&mut self, position_ms: u64, duration_ms: u64) -> Step {
        if self.armed == Armed::Off {
            return Step::Nothing;
        }
        let heard = self.heard;
        let at_the_end = duration_ms > 0 && position_ms + LAST_TICK_MS >= duration_ms;
        if heard.queue_len == 0 || (!heard.playing && (heard.ended || at_the_end)) {
            // Nothing is left to sleep through.
            self.armed = Armed::Off;
            return Step::Ended;
        }
        if self.armed == Armed::EndOfTrack
            && heard.playing
            && end_of_track_due(position_ms, duration_ms, heard.crossfade_ms)
        {
            self.armed = Armed::Off;
            return Step::Fire;
        }
        Step::Nothing
    }
}

/// Whether the fade has to start now to end with the track: once it, and the
/// crossfade before it, is all that is left. The engine stops crossfading once
/// the fade runs, so this keeps the fade on this track. `endOfTrackDue` in
/// `ui/src/lib/sleepTimer.svelte.ts` is the same rule, for an update that waits
/// for the end of the track.
fn end_of_track_due(position_ms: u64, duration_ms: u64, crossfade_ms: u32) -> bool {
    let left = duration_ms.saturating_sub(position_ms);
    left > 0 && left <= FADE_MS + u64::from(crossfade_ms)
}

fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Default)]
pub struct SleepTimer {
    core: Mutex<Core>,
}

impl SleepTimer {
    pub fn dto(&self) -> SleepTimerDto {
        self.core.lock().unwrap().dto(wall_ms())
    }
}

/// Set the timer, replacing the one that runs. What plays now counts at once:
/// over an empty queue it is off again, and in the last seconds of a track its
/// end is now.
pub fn set(state: &AppState, request: SleepRequest) -> Result<SleepTimerDto, String> {
    let player = state
        .player()
        .ok_or_else(|| "playback is not ready".to_string())?;
    let run = state.sleep.core.lock().unwrap().set(request, wall_ms());
    let step = {
        let now = player.engine.state();
        state.sleep.core.lock().unwrap().on_state(&now)
    };
    if step == Step::Fire {
        fire(state);
    }
    if matches!(request, SleepRequest::Minutes(_)) && step == Step::Nothing {
        start_clock(state, run);
    }
    state.sleep_timer_changed();
    Ok(state.sleep.dto())
}

/// The engine's events, on `oxitide-events`.
pub fn on_event(state: &AppState, event: &EngineEvent) {
    let step = state.sleep.core.lock().unwrap().on_event(event);
    match step {
        Step::Nothing => return,
        Step::Ended => {}
        Step::Fire => fire(state),
    }
    state.sleep_timer_changed();
}

fn fire(state: &AppState) {
    let Some(player) = state.player() else {
        return;
    };
    if let Err(e) = player.engine.handle(EngineCmd::FadeAndPause {
        duration_ms: FADE_MS,
    }) {
        tracing::warn!("the sleep timer could not pause: {e}");
    }
}

/// Counts arming `run` down. It ends with it.
fn start_clock(state: &AppState, run: u64) {
    let Some(app) = state.app_handle() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            let left = state.sleep.core.lock().unwrap().look(run, wall_ms());
            match left {
                None => return,
                Some(0) => {
                    fire(&state);
                    state.sleep_timer_changed();
                    return;
                }
                Some(left) => {
                    tokio::time::sleep(LOOK_EVERY.min(Duration::from_millis(left))).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::events::tests::{item, playback};

    const NOW: u64 = 1_790_000_000_000;
    const MINUTE: u64 = 60_000;

    /// A state at `position_ms` of a track of 60 s, with `queue` tracks.
    fn state(position_ms: u64, playing: bool, queue: usize) -> PlaybackState {
        PlaybackState {
            playing,
            position_ms,
            duration_ms: 60_000,
            ..playback((1..=queue as u64).map(item).collect(), Some(0))
        }
    }

    fn position(position_ms: u64) -> EngineEvent {
        EngineEvent::Position {
            position_ms,
            duration_ms: 60_000,
            lead_ms: 0,
        }
    }

    /// A timer over a track that plays.
    fn armed(request: SleepRequest) -> (Core, u64) {
        let mut core = Core::default();
        let run = core.set(request, NOW);
        assert_eq!(core.on_state(&state(1_000, true, 2)), Step::Nothing);
        (core, run)
    }

    #[test]
    fn minutes_count_down_and_fire_once() {
        let (mut core, run) = armed(SleepRequest::Minutes(15));
        assert_eq!(
            core.dto(NOW),
            SleepTimerDto {
                mode: SleepMode::Duration,
                minutes: Some(15),
                left_ms: Some(15 * MINUTE),
            }
        );
        assert_eq!(core.look(run, NOW + MINUTE), Some(14 * MINUTE));
        assert_eq!(core.dto(NOW + MINUTE).left_ms, Some(14 * MINUTE));
        assert_eq!(core.look(run, NOW + 15 * MINUTE), Some(0));
        assert_eq!(core.dto(NOW + 15 * MINUTE), SleepTimerDto::default());
        assert_eq!(core.look(run, NOW + 16 * MINUTE), None, "only once");
    }

    #[test]
    fn a_timer_turned_off_never_fires() {
        let (mut core, run) = armed(SleepRequest::Minutes(1));
        core.set(SleepRequest::Off, NOW + MINUTE / 2);
        assert_eq!(core.look(run, NOW + 2 * MINUTE), None);
        assert_eq!(core.dto(NOW).mode, SleepMode::Off);
    }

    /// The PC and a phone set it in turn: the last one counts, and the clock
    /// of the one before it does nothing any more.
    #[test]
    fn a_new_timer_replaces_the_one_before_it() {
        let (mut core, first) = armed(SleepRequest::Minutes(60));
        let second = core.set(SleepRequest::Minutes(15), NOW + 10_000);
        assert_eq!(core.dto(NOW + 10_000).minutes, Some(15));
        assert_eq!(core.look(first, NOW + 14 * MINUTE), None);
        assert_eq!(core.look(second, NOW + 14 * MINUTE), Some(MINUTE + 10_000));
        core.set(SleepRequest::EndOfTrack, NOW + 14 * MINUTE);
        assert_eq!(core.look(second, NOW + 16 * MINUTE), None);
        assert_eq!(core.dto(NOW).mode, SleepMode::EndOfTrack);
    }

    /// The wall clock went on while the PC slept.
    #[test]
    fn a_pc_that_slept_through_the_end_pauses_as_it_wakes() {
        let (mut core, run) = armed(SleepRequest::Minutes(30));
        assert_eq!(core.look(run, NOW + 5 * MINUTE), Some(25 * MINUTE));
        assert_eq!(core.look(run, NOW + 8 * 60 * MINUTE), Some(0));
    }

    #[test]
    fn the_end_of_the_track_fires_with_the_fades_length_left() {
        let (mut core, _) = armed(SleepRequest::EndOfTrack);
        assert_eq!(core.on_event(&position(54_600)), Step::Nothing);
        assert_eq!(core.on_event(&position(55_200)), Step::Fire);
        assert_eq!(core.dto(NOW).mode, SleepMode::Off);
        assert_eq!(core.on_event(&position(55_800)), Step::Nothing);
    }

    #[test]
    fn a_crossfade_starts_the_fade_that_much_earlier() {
        let (mut core, _) = armed(SleepRequest::EndOfTrack);
        core.on_state(&PlaybackState {
            crossfade_ms: 6_000,
            ..state(1_000, true, 2)
        });
        assert_eq!(core.on_event(&position(48_400)), Step::Nothing);
        assert_eq!(core.on_event(&position(49_000)), Step::Fire);
    }

    #[test]
    fn a_pause_and_a_track_without_a_length_do_not_fire_the_end_of_the_track() {
        let (mut core, _) = armed(SleepRequest::EndOfTrack);
        assert_eq!(core.on_state(&state(59_000, false, 2)), Step::Nothing);
        core.on_state(&state(1_000, true, 2));
        assert_eq!(core.observe(0, 0), Step::Nothing);
        assert_eq!(core.dto(NOW).mode, SleepMode::EndOfTrack);
    }

    #[test]
    fn a_queue_that_is_over_ends_the_timer() {
        for request in [SleepRequest::Minutes(30), SleepRequest::EndOfTrack] {
            // Emptied.
            let (mut core, run) = armed(request);
            assert_eq!(core.on_state(&state(0, false, 0)), Step::Ended);
            assert_eq!(core.look(run, NOW + 31 * MINUTE), None);
            // Played to its end; the last position lags it by up to a tick.
            let (mut core, _) = armed(request);
            assert_eq!(core.on_state(&state(59_600, false, 2)), Step::Ended);
            // A cast says so without a position near the end.
            let (mut core, _) = armed(request);
            let cast_over = PlaybackState {
                ended: true,
                ..state(40_000, false, 2)
            };
            assert_eq!(core.on_state(&cast_over), Step::Ended);
            // A pause in the middle keeps it.
            let (mut core, _) = armed(request);
            assert_eq!(core.on_state(&state(30_000, false, 2)), Step::Nothing);
        }
    }

    #[test]
    fn requests_are_bounded() {
        use SleepRequest as S;
        assert_eq!(S::from_args(None, None), Ok(S::Off));
        assert_eq!(S::from_args(None, Some(false)), Ok(S::Off));
        assert_eq!(S::from_args(None, Some(true)), Ok(S::EndOfTrack));
        assert_eq!(S::from_args(Some(1), None), Ok(S::Minutes(1)));
        assert_eq!(
            S::from_args(Some(1_440), Some(false)),
            Ok(S::Minutes(1_440))
        );
        assert!(S::from_args(Some(0), None).is_err());
        assert!(S::from_args(Some(1_441), None).is_err());
        assert!(S::from_args(Some(15), Some(true)).is_err());
    }

    #[test]
    fn the_wire_names_are_camel_case() {
        let (core, _) = armed(SleepRequest::Minutes(15));
        assert_eq!(
            serde_json::to_value(core.dto(NOW)).unwrap(),
            serde_json::json!({"mode": "duration", "minutes": 15, "leftMs": 900_000})
        );
        let (core, _) = armed(SleepRequest::EndOfTrack);
        assert_eq!(
            serde_json::to_value(core.dto(NOW)).unwrap(),
            serde_json::json!({"mode": "endOfTrack", "minutes": null, "leftMs": null})
        );
    }

    #[test]
    fn the_fade_starts_when_it_and_the_crossfade_are_all_that_is_left() {
        assert!(!end_of_track_due(200_000 - FADE_MS - 1, 200_000, 0));
        assert!(end_of_track_due(200_000 - FADE_MS, 200_000, 0));
        assert!(end_of_track_due(199_999, 200_000, 0));
        assert!(end_of_track_due(200_000 - FADE_MS - 3_000, 200_000, 3_000));
        assert!(!end_of_track_due(200_000 - FADE_MS - 3_001, 200_000, 3_000));
        assert!(!end_of_track_due(0, 0, 0));
        assert!(!end_of_track_due(200_000, 200_000, 0));
        assert!(!end_of_track_due(200_500, 200_000, 0));
    }
}
