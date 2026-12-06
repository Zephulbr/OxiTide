//! When the analysis job runs and when it waits (V2-D28, V2-D42), as pure functions over
//! plain inputs, so each rule is tested without a thread, a clock or a device.

use std::time::Duration;

use oxitide_local::volume::{DriveClass, SeekPenalty, VolumeId};
use serde::Serialize;

/// How long the job keeps waiting after it last saw a scan running.
pub const SCAN_SETTLE: Duration = Duration::from_secs(5);
/// How long the job waits after a track starts, playback resumes or a seek.
pub const START_SETTLE: Duration = Duration::from_secs(10);
/// With AutoMix on, the job waits while the playing track has less than this left: the
/// engine plans the transition over its last part (holding back the tail, pre-reading the
/// next track's head).
pub const TRANSITION_WINDOW_MS: u64 = 30_000;

/// What `OXITIDE_PERF_SCENARIO` says about the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfMode {
    /// No perf run: the settings decide.
    None,
    /// S16 and S16-local measure playback while the job analyses: the job is on whatever
    /// the settings say, and *Pause analysis while playing* does not apply.
    S16,
    /// Any other scenario, S16's job-off run (`S16-local-off`) included: the job is off,
    /// so it cannot move that scenario's numbers.
    Other,
}

impl PerfMode {
    /// The mode for a scenario name (`None` when the variable is unset).
    pub fn of(scenario: Option<&str>) -> Self {
        match scenario.map(str::trim) {
            None | Some("") => PerfMode::None,
            Some(name)
                if name.eq_ignore_ascii_case("S16") || name.eq_ignore_ascii_case("S16-local") =>
            {
                PerfMode::S16
            }
            Some(_) => PerfMode::Other,
        }
    }
}

/// Why the job is not analysing, as the status reports it (`snake_case` strings; the UI
/// words them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    /// *Analyse library* is off.
    Off,
    /// A perf scenario other than S16 is running.
    Perf,
    /// Local is off, not set up, still opening or removed.
    Unavailable,
    /// A scan is running, or ended a moment ago.
    Scan,
    /// A track started, playback resumed or a seek happened a moment ago.
    Playback,
    /// AutoMix is about to plan a transition.
    Transition,
    /// The computer runs on battery.
    Battery,
    /// *Pause analysis while playing* is on and something plays.
    Playing,
    /// What is left to analyse is on the drive of the playing file.
    Drive,
}

/// Everything a decision depends on, read at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inputs {
    /// *Analyse library*.
    pub enabled: bool,
    /// *Pause analysis while playing*.
    pub pause_while_playing: bool,
    pub perf: PerfMode,
    /// Local is on and its index is open.
    pub local_ready: bool,
    pub scan_running: bool,
    /// Since the job last saw a scan running; `None` when it never did.
    pub since_scan: Option<Duration>,
    /// `true` only when the OS says the computer runs on battery (unknown is mains).
    pub on_battery: bool,
    pub playing: bool,
    /// Since the last track start, resume or seek; `None` when nothing started.
    pub since_start: Option<Duration>,
    /// AutoMix is on (a crossfade length and an AutoMix behaviour).
    pub automix: bool,
    /// What is left of the playing track, when known.
    pub remaining_ms: Option<u64>,
    /// The drive of the playing file, when a local track plays.
    pub playing_drive: Option<PlayingDrive>,
}

/// The volume of the playing file, what its disk is, and whether the user marked the drive
/// to be read beside playback (`[local] read_beside_playback`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayingDrive {
    pub volume: VolumeId,
    pub class: DriveClass,
    pub marked: bool,
}

/// Whether the files on the playing file's drive wait while it plays. The yield exists so
/// a second reader does not starve playback's read-ahead on a slow disk.
///
/// Read beside playback: a drive built into the computer (owner, 2026-11-26: a one-drive
/// library would otherwise be analysed only while nothing plays) and an external USB or
/// FireWire disk that says it has no seek penalty, an SSD (owner, 2026-11-27, T49). Left
/// to playback: an external disk that seeks or does not say (many USB bridges answer
/// nothing, or call an SSD rotational), removable media and memory cards (which report no
/// seek penalty and are still slow at a second reader), network drives, and a drive that
/// could not be classified.
///
/// `marked`: the user said this drive is an SSD (owner, 2026-11-27, evening, T51). It
/// changes the answer for an external disk that seeks or does not say only
/// ([`can_be_marked`]); on any other class it changes nothing, so the safe side stays
/// the default.
pub fn same_drive_yields(class: DriveClass, marked: bool) -> bool {
    match class {
        DriveClass::Internal | DriveClass::ExternalDisk(SeekPenalty::None) => false,
        DriveClass::ExternalDisk(SeekPenalty::Incurs | SeekPenalty::Unknown) => !marked,
        DriveClass::Removable | DriveClass::Network | DriveClass::Unknown => true,
    }
}

/// Whether the user's mark can change [`same_drive_yields`] for a drive of `class`: an
/// external USB or FireWire disk that says it seeks or does not say. The folder list offers
/// the switch for these only.
pub fn can_be_marked(class: DriveClass) -> bool {
    matches!(
        class,
        DriveClass::ExternalDisk(SeekPenalty::Incurs | SeekPenalty::Unknown)
    )
}

/// What the job does now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Analyse the next track, leaving the files on `skip` (the playing file's drive,
    /// when it yields: [`same_drive_yields`]) for later.
    Run {
        skip: Option<VolumeId>,
    },
    Wait(PauseReason),
}

/// The job's rule, first match wins (the order is the status's precedence too).
pub fn decide(inputs: &Inputs) -> Decision {
    let enabled = match inputs.perf {
        PerfMode::Other => return Decision::Wait(PauseReason::Perf),
        PerfMode::S16 => true,
        PerfMode::None => inputs.enabled,
    };
    if !enabled {
        return Decision::Wait(PauseReason::Off);
    }
    if !inputs.local_ready {
        return Decision::Wait(PauseReason::Unavailable);
    }
    if inputs.scan_running || inputs.since_scan.is_some_and(|since| since < SCAN_SETTLE) {
        return Decision::Wait(PauseReason::Scan);
    }
    if inputs.on_battery {
        return Decision::Wait(PauseReason::Battery);
    }
    if inputs.playing {
        if inputs.pause_while_playing && inputs.perf != PerfMode::S16 {
            return Decision::Wait(PauseReason::Playing);
        }
        if inputs.since_start.is_some_and(|since| since < START_SETTLE) {
            return Decision::Wait(PauseReason::Playback);
        }
        if inputs.automix
            && inputs
                .remaining_ms
                .is_some_and(|left| left < TRANSITION_WINDOW_MS)
        {
            return Decision::Wait(PauseReason::Transition);
        }
    }
    Decision::Run {
        skip: inputs
            .playing_drive
            .as_ref()
            .filter(|drive| inputs.playing && same_drive_yields(drive.class, drive.marked))
            .map(|drive| drive.volume.clone()),
    }
}

/// How many tracks the job analyses at once (owner, 2026-12-05): `setting` (*Tracks
/// analysed at once*) while nothing plays, one while something does, so playback never
/// shares the computer with more than one decode. Never more than the processor's cores
/// less one (`cores` is what the OS reports), so the app and the rest of the computer keep
/// a core; never fewer than one.
pub fn tracks_at_once(playing: bool, setting: usize, cores: usize) -> usize {
    if playing {
        return 1;
    }
    setting.min(cores.saturating_sub(1)).max(1)
}

/// Whether the file being analysed (on `analysing`) is abandoned now rather than finished.
/// Only a stop of the whole job or a clash with what plays does that: the job turned off
/// (or forced off), Local gone, *Pause analysis while playing* with playback on, or a
/// local file now playing from the same drive. A scan, a recent start, the AutoMix window
/// or battery only gate the **next** file: analysing one file takes seconds, and an
/// abandoned one is decoded again from its start. A file on a drive read beside playback
/// (an internal one, an external SSD) is not abandoned for what plays from it.
pub fn interrupts(decision: &Decision, analysing: &VolumeId) -> bool {
    match decision {
        Decision::Wait(
            PauseReason::Off | PauseReason::Perf | PauseReason::Unavailable | PauseReason::Playing,
        ) => true,
        Decision::Wait(_) => false,
        Decision::Run { skip } => skip.as_ref() == Some(analysing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVE: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000c1}";
    const OTHER: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000c2}";

    /// Idle on mains with nothing playing: the job runs.
    fn idle() -> Inputs {
        Inputs {
            enabled: true,
            pause_while_playing: false,
            perf: PerfMode::None,
            local_ready: true,
            scan_running: false,
            since_scan: None,
            on_battery: false,
            playing: false,
            since_start: None,
            automix: false,
            remaining_ms: None,
            playing_drive: None,
        }
    }

    fn drive(class: DriveClass) -> Option<PlayingDrive> {
        Some(PlayingDrive {
            volume: VolumeId::from_stored(DRIVE),
            class,
            marked: false,
        })
    }

    fn marked(class: DriveClass) -> Option<PlayingDrive> {
        Some(PlayingDrive {
            marked: true,
            ..drive(class).unwrap()
        })
    }

    /// Playing a local file from `DRIVE`, a removable drive, well into it.
    fn playing() -> Inputs {
        Inputs {
            playing: true,
            since_start: Some(Duration::from_secs(60)),
            remaining_ms: Some(120_000),
            playing_drive: drive(DriveClass::Removable),
            ..idle()
        }
    }

    #[test]
    fn an_internal_drive_is_read_beside_playback() {
        assert!(!same_drive_yields(DriveClass::Internal, false));
    }

    #[test]
    fn an_external_disk_with_no_seek_penalty_is_read_beside_playback() {
        assert!(!same_drive_yields(
            DriveClass::ExternalDisk(SeekPenalty::None),
            false
        ));
    }

    #[test]
    fn an_external_disk_that_seeks_yields() {
        assert!(same_drive_yields(
            DriveClass::ExternalDisk(SeekPenalty::Incurs),
            false
        ));
    }

    /// A bridge that passes on no answer, or a malformed one.
    #[test]
    fn an_external_disk_that_does_not_say_yields() {
        assert!(same_drive_yields(
            DriveClass::ExternalDisk(SeekPenalty::Unknown),
            false
        ));
    }

    /// Removable media, SD and MMC cards (which report no seek penalty), optical drives.
    #[test]
    fn removable_media_and_memory_cards_yield() {
        assert!(same_drive_yields(DriveClass::Removable, false));
    }

    #[test]
    fn a_network_drive_yields() {
        assert!(same_drive_yields(DriveClass::Network, false));
    }

    #[test]
    fn a_drive_that_could_not_be_classified_yields() {
        assert!(same_drive_yields(DriveClass::Unknown, false));
    }

    /// The user's mark (T51): the user says an external disk that seeks or does not say is
    /// an SSD. It is read beside playback then.
    #[test]
    fn a_marked_external_disk_that_seeks_or_does_not_say_is_read_beside_playback() {
        for penalty in [SeekPenalty::Incurs, SeekPenalty::Unknown] {
            let class = DriveClass::ExternalDisk(penalty);
            assert!(!same_drive_yields(class, true), "{class:?}");
            assert!(can_be_marked(class), "{class:?}");
        }
    }

    /// The safe side: a mark on any other class changes nothing.
    #[test]
    fn a_mark_on_any_other_class_changes_nothing() {
        for class in [
            DriveClass::Internal,
            DriveClass::ExternalDisk(SeekPenalty::None),
            DriveClass::Removable,
            DriveClass::Network,
            DriveClass::Unknown,
        ] {
            assert_eq!(
                same_drive_yields(class, true),
                same_drive_yields(class, false),
                "{class:?}"
            );
            assert!(!can_be_marked(class), "{class:?}");
        }
        // Spelled out: a marked card or network drive still yields.
        assert!(same_drive_yields(DriveClass::Removable, true));
        assert!(same_drive_yields(DriveClass::Network, true));
        assert!(same_drive_yields(DriveClass::Unknown, true));
    }

    #[test]
    fn a_marked_external_disk_is_analysed_while_it_plays_and_unmarking_it_abandons_the_file() {
        let volume = VolumeId::from_stored(DRIVE);
        for penalty in [SeekPenalty::Incurs, SeekPenalty::Unknown] {
            let on = Inputs {
                playing_drive: marked(DriveClass::ExternalDisk(penalty)),
                ..playing()
            };
            assert_eq!(decide(&on), run(), "{penalty:?}");
            assert!(!interrupts(&decide(&on), &volume), "{penalty:?}");
            // The mark cleared while a file on that drive is in flight: the next look
            // abandons it, as any same-drive clash does.
            let off = Inputs {
                playing_drive: drive(DriveClass::ExternalDisk(penalty)),
                ..playing()
            };
            assert!(interrupts(&decide(&off), &volume), "{penalty:?}");
        }
        // A marked card still waits.
        let card = Inputs {
            playing_drive: marked(DriveClass::Removable),
            ..playing()
        };
        assert_eq!(
            decide(&card),
            Decision::Run {
                skip: Some(volume.clone())
            }
        );
    }

    fn run() -> Decision {
        Decision::Run { skip: None }
    }

    #[test]
    fn idle_on_mains_the_job_runs_over_every_drive() {
        assert_eq!(decide(&idle()), run());
    }

    #[test]
    fn analyse_library_off_and_local_unavailable_stop_it() {
        assert_eq!(
            decide(&Inputs {
                enabled: false,
                ..idle()
            }),
            Decision::Wait(PauseReason::Off)
        );
        assert_eq!(
            decide(&Inputs {
                local_ready: false,
                ..idle()
            }),
            Decision::Wait(PauseReason::Unavailable)
        );
    }

    #[test]
    fn a_scan_and_the_seconds_after_it_hold_the_job() {
        assert_eq!(
            decide(&Inputs {
                scan_running: true,
                ..idle()
            }),
            Decision::Wait(PauseReason::Scan)
        );
        assert_eq!(
            decide(&Inputs {
                since_scan: Some(SCAN_SETTLE - Duration::from_millis(1)),
                ..idle()
            }),
            Decision::Wait(PauseReason::Scan)
        );
        assert_eq!(
            decide(&Inputs {
                since_scan: Some(SCAN_SETTLE),
                ..idle()
            }),
            run()
        );
    }

    #[test]
    fn a_start_or_seek_holds_it_for_ten_seconds_while_playing() {
        let just = Inputs {
            since_start: Some(START_SETTLE - Duration::from_millis(1)),
            ..playing()
        };
        assert_eq!(decide(&just), Decision::Wait(PauseReason::Playback));
        let settled = Inputs {
            since_start: Some(START_SETTLE),
            ..playing()
        };
        assert!(matches!(decide(&settled), Decision::Run { .. }));
        // Paused after a seek: nothing plays, nothing to protect.
        let paused = Inputs {
            playing: false,
            ..just
        };
        assert_eq!(decide(&paused), run());
    }

    #[test]
    fn with_automix_on_the_last_thirty_seconds_of_a_track_hold_it() {
        let tail = Inputs {
            automix: true,
            remaining_ms: Some(TRANSITION_WINDOW_MS - 1),
            ..playing()
        };
        assert_eq!(decide(&tail), Decision::Wait(PauseReason::Transition));
        assert!(matches!(
            decide(&Inputs {
                remaining_ms: Some(TRANSITION_WINDOW_MS),
                ..tail.clone()
            }),
            Decision::Run { .. }
        ));
        // AutoMix off: the engine plans nothing there.
        assert!(matches!(
            decide(&Inputs {
                automix: false,
                ..tail.clone()
            }),
            Decision::Run { .. }
        ));
        // An unknown length is no tail.
        assert!(matches!(
            decide(&Inputs {
                remaining_ms: None,
                ..tail
            }),
            Decision::Run { .. }
        ));
    }

    #[test]
    fn an_internal_drive_or_external_ssd_is_analysed_while_it_plays_and_every_other_one_waits() {
        for beside in [
            DriveClass::Internal,
            DriveClass::ExternalDisk(SeekPenalty::None),
        ] {
            let inputs = Inputs {
                playing_drive: drive(beside),
                ..playing()
            };
            assert_eq!(decide(&inputs), run(), "{beside:?}");
            // The file in flight on that drive goes on.
            assert!(
                !interrupts(&decide(&inputs), &VolumeId::from_stored(DRIVE)),
                "{beside:?}"
            );
        }
        let internal = Inputs {
            playing_drive: drive(DriveClass::Internal),
            ..playing()
        };
        for class in [
            DriveClass::ExternalDisk(SeekPenalty::Incurs),
            DriveClass::ExternalDisk(SeekPenalty::Unknown),
            DriveClass::Removable,
            DriveClass::Network,
            DriveClass::Unknown,
        ] {
            let other = Inputs {
                playing_drive: drive(class),
                ..playing()
            };
            let decision = decide(&other);
            assert_eq!(
                decision,
                Decision::Run {
                    skip: Some(VolumeId::from_stored(DRIVE))
                },
                "{class:?}"
            );
            assert!(
                interrupts(&decision, &VolumeId::from_stored(DRIVE)),
                "{class:?}"
            );
        }
        // The other yields still hold the job on an internal drive.
        assert_eq!(
            decide(&Inputs {
                pause_while_playing: true,
                ..internal
            }),
            Decision::Wait(PauseReason::Playing)
        );
    }

    #[test]
    fn while_a_local_file_plays_its_drive_is_left_for_later() {
        assert_eq!(
            decide(&playing()),
            Decision::Run {
                skip: Some(VolumeId::from_stored(DRIVE))
            }
        );
        // A TIDAL track (no local volume) skips nothing; so does a stopped player.
        assert_eq!(
            decide(&Inputs {
                playing_drive: None,
                ..playing()
            }),
            run()
        );
        assert_eq!(
            decide(&Inputs {
                playing: false,
                ..playing()
            }),
            run()
        );
    }

    #[test]
    fn on_battery_it_pauses_and_on_mains_it_resumes() {
        let battery = Inputs {
            on_battery: true,
            ..idle()
        };
        assert_eq!(decide(&battery), Decision::Wait(PauseReason::Battery));
        assert_eq!(
            decide(&Inputs {
                on_battery: false,
                ..battery
            }),
            run()
        );
    }

    #[test]
    fn pause_while_playing_holds_it_only_while_something_plays() {
        let pausing = Inputs {
            pause_while_playing: true,
            ..playing()
        };
        assert_eq!(decide(&pausing), Decision::Wait(PauseReason::Playing));
        assert_eq!(
            decide(&Inputs {
                playing: false,
                ..pausing
            }),
            run()
        );
    }

    #[test]
    fn a_perf_run_forces_the_job_off_except_in_s16_which_turns_it_on() {
        assert_eq!(PerfMode::of(None), PerfMode::None);
        assert_eq!(PerfMode::of(Some("")), PerfMode::None);
        assert_eq!(PerfMode::of(Some("s16")), PerfMode::S16);
        assert_eq!(PerfMode::of(Some("S16-local")), PerfMode::S16);
        assert_eq!(PerfMode::of(Some("S16-local-off")), PerfMode::Other);
        assert_eq!(PerfMode::of(Some("S4")), PerfMode::Other);
        assert_eq!(
            decide(&Inputs {
                perf: PerfMode::Other,
                ..idle()
            }),
            Decision::Wait(PauseReason::Perf)
        );
        // S16: on even with the setting off, and playing does not pause it.
        let s16 = Inputs {
            perf: PerfMode::S16,
            enabled: false,
            pause_while_playing: true,
            ..playing()
        };
        assert!(matches!(decide(&s16), Decision::Run { .. }));
        // The other yields still apply in S16.
        assert_eq!(
            decide(&Inputs {
                scan_running: true,
                ..s16
            }),
            Decision::Wait(PauseReason::Scan)
        );
    }

    #[test]
    fn several_tracks_at_once_only_while_nothing_plays_and_a_core_is_left_free() {
        // Nothing plays: the setting, as far as the cores allow.
        assert_eq!(tracks_at_once(false, 4, 16), 4);
        assert_eq!(tracks_at_once(false, 2, 16), 2);
        assert_eq!(tracks_at_once(false, 1, 16), 1);
        assert_eq!(tracks_at_once(false, 4, 4), 3, "one core left free");
        assert_eq!(tracks_at_once(false, 4, 2), 1);
        assert_eq!(tracks_at_once(false, 4, 1), 1, "never fewer than one");
        assert_eq!(tracks_at_once(false, 0, 16), 1);
        // Something plays: one at a time, whatever the setting.
        assert_eq!(tracks_at_once(true, 4, 16), 1);
    }

    #[test]
    fn only_a_stop_or_a_clash_with_playback_abandons_the_file_in_flight() {
        let drive = VolumeId::from_stored(DRIVE);
        let other = VolumeId::from_stored(OTHER);
        for reason in [
            PauseReason::Off,
            PauseReason::Perf,
            PauseReason::Unavailable,
            PauseReason::Playing,
        ] {
            assert!(interrupts(&Decision::Wait(reason), &drive), "{reason:?}");
        }
        for reason in [
            PauseReason::Scan,
            PauseReason::Playback,
            PauseReason::Transition,
            PauseReason::Battery,
            PauseReason::Drive,
        ] {
            assert!(!interrupts(&Decision::Wait(reason), &drive), "{reason:?}");
        }
        assert!(interrupts(
            &Decision::Run {
                skip: Some(drive.clone())
            },
            &drive
        ));
        assert!(!interrupts(&Decision::Run { skip: Some(other) }, &drive));
        assert!(!interrupts(&Decision::Run { skip: None }, &drive));
    }
}
