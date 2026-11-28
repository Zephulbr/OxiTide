use std::sync::mpsc::SyncSender;

use oxitide_audio::engine::{EngineCmd, EngineEvent};
use oxitide_audio::queue::QueueItem;
use oxitide_core::{ArtRef, TrackRef};

#[cfg(windows)]
#[path = "media_controls_win.rs"]
mod win;

#[cfg(target_os = "linux")]
#[path = "media_controls_linux.rs"]
mod linux;

#[cfg(windows)]
pub use win::MediaSession;

#[cfg(target_os = "linux")]
pub use linux::MediaSession;

#[cfg(not(any(windows, target_os = "linux")))]
pub use stub::MediaSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayState {
    Playing,
    Paused,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMeta {
    pub track_id: TrackRef,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub cover: Option<ArtRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionUpdate {
    Track(Option<TrackMeta>),
    Playback(PlayState),
    Position { position_ms: u64, duration_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCommand {
    PlayPause,
    Next,
    Prev,
    Seek(u64),
}

#[derive(Clone)]
pub struct SessionSender {
    tx: SyncSender<SessionUpdate>,
}

impl SessionSender {
    pub(crate) fn new(tx: SyncSender<SessionUpdate>) -> Self {
        Self { tx }
    }

    pub fn send(&self, update: SessionUpdate) {
        let _ = self.tx.try_send(update);
    }
}

/// The only rule for artwork that may be fetched or handed to the OS
/// (V2-D19/D34): a TIDAL image id expands to the CDN, an absolute URL is taken
/// only on TIDAL's two image hosts, and every other source has no cover yet.
pub(crate) fn art_url(cover: &ArtRef, size: u32, base: &str) -> Option<String> {
    match cover.source() {
        "tidal" if is_dashed_uuid(cover.id()) => Some(format!(
            "{base}/{}/{size}x{size}.jpg",
            cover.id().replace('-', "/")
        )),
        "url" => {
            let url = cover.id();
            let tidal_host = url.starts_with("https://resources.tidal.com/")
                || url.starts_with("https://images.tidal.com/");
            (tidal_host && !url.contains("..")).then(|| url.to_string())
        }
        _ => None,
    }
}

/// A cover URL for SMTC, MPRIS and Discord. A local cover has none: its
/// thumbnail stays on this machine, and the media sessions read it directly.
pub fn cover_url(cover: &ArtRef, size: u32) -> Option<String> {
    art_url(cover, size, "https://resources.tidal.com/images")
}

/// The `file://` URL of a cached thumbnail, for MPRIS's `mpris:artUrl`. A path
/// that is not absolute has none.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn file_url(path: &std::path::Path) -> Option<String> {
    url::Url::from_file_path(path)
        .ok()
        .map(|url| url.to_string())
}

/// A dashed TIDAL image id (the form the CDN paths are built from).
fn is_dashed_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, &byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn track_meta(item: &QueueItem) -> TrackMeta {
    TrackMeta {
        track_id: item.track_id.clone(),
        title: item.title.clone(),
        artist: item.artist.clone(),
        album: item.album.clone(),
        duration_ms: item.duration_secs as u64 * 1000,
        cover: item.cover.clone(),
    }
}

pub fn plan(
    event: &EngineEvent,
    last_track: Option<TrackRef>,
) -> (Vec<SessionUpdate>, Option<TrackRef>) {
    match event {
        EngineEvent::NowPlaying(Some(item)) => {
            let id = Some(item.track_id.clone());
            if last_track == id {
                (Vec::new(), last_track)
            } else {
                (vec![SessionUpdate::Track(Some(track_meta(item)))], id)
            }
        }
        EngineEvent::NowPlaying(None) => (
            vec![
                SessionUpdate::Track(None),
                SessionUpdate::Playback(PlayState::Stopped),
            ],
            None,
        ),
        EngineEvent::State(snapshot) => match &snapshot.current {
            Some(item) => {
                let play = if snapshot.playing {
                    PlayState::Playing
                } else {
                    PlayState::Paused
                };
                let mut updates = vec![SessionUpdate::Playback(play)];
                let id = Some(item.track_id.clone());
                if last_track == id {
                    (updates, last_track)
                } else {
                    updates.insert(0, SessionUpdate::Track(Some(track_meta(item))));
                    (updates, id)
                }
            }
            None => (
                vec![
                    SessionUpdate::Track(None),
                    SessionUpdate::Playback(PlayState::Stopped),
                ],
                None,
            ),
        },
        EngineEvent::Position {
            position_ms,
            duration_ms,
            ..
        } => {
            let position = if *duration_ms > 0 {
                (*position_ms).min(*duration_ms)
            } else {
                *position_ms
            };
            (
                vec![SessionUpdate::Position {
                    position_ms: position,
                    duration_ms: *duration_ms,
                }],
                last_track,
            )
        }
        EngineEvent::Beat(_) | EngineEvent::Error { .. } => (Vec::new(), last_track),
    }
}

pub fn to_engine_cmd(cmd: ControlCommand) -> EngineCmd {
    match cmd {
        ControlCommand::PlayPause => EngineCmd::PlayPause,
        ControlCommand::Next => EngineCmd::Next,
        ControlCommand::Prev => EngineCmd::Prev,
        ControlCommand::Seek(ms) => EngineCmd::Seek(ms),
    }
}

/// The MPRIS-facing playback snapshot. Platform-neutral so the fold below is
/// unit-tested on Windows; only the Linux adapter turns it into D-Bus calls.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MprisState {
    pub track: Option<TrackMeta>,
    pub status: PlayState,
    pub position_ms: u64,
    pub duration_ms: u64,
    /// MPRIS `Stop` was the last transport request. The engine has no stop
    /// state (it pauses at 0), so its paused reports keep showing `Stopped`
    /// until playback resumes or the track changes.
    pub stopped: bool,
}

/// What the adapter must push after folding one session update.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MprisEffect {
    /// Metadata (or its clearing) changed.
    Track,
    /// Playback status changed.
    Playback,
    /// Position advanced; `seeked` is true when it jumped unexpectedly.
    Position { seeked: bool },
}

/// Position updates arrive about every 500 ms while playing; a jump larger
/// than this from the expected progression is an external seek.
#[cfg(any(target_os = "linux", test))]
const SEEK_TOLERANCE_MS: u64 = 1_500;

/// Whether a position update jumped (an external seek) rather than progressed.
#[cfg(any(target_os = "linux", test))]
fn is_seek(previous: PlayState, previous_ms: u64, elapsed_ms: u64, incoming_ms: u64) -> bool {
    previous == PlayState::Playing
        && incoming_ms.abs_diff(previous_ms.saturating_add(elapsed_ms)) > SEEK_TOLERANCE_MS
}

/// Fold one neutral session update into the snapshot and report what changed.
#[cfg(any(target_os = "linux", test))]
pub fn apply_session_update(
    state: &mut MprisState,
    update: &SessionUpdate,
    elapsed_ms: u64,
) -> MprisEffect {
    match update {
        SessionUpdate::Track(track) => {
            state.track = track.clone();
            state.position_ms = 0;
            state.duration_ms = track.as_ref().map_or(0, |track| track.duration_ms);
            state.stopped = false;
            MprisEffect::Track
        }
        SessionUpdate::Playback(play) => {
            if *play != PlayState::Paused {
                state.stopped = false;
            }
            state.status = if state.stopped {
                PlayState::Stopped
            } else {
                *play
            };
            MprisEffect::Playback
        }
        SessionUpdate::Position {
            position_ms,
            duration_ms,
        } => {
            let seeked = is_seek(state.status, state.position_ms, elapsed_ms, *position_ms);
            state.position_ms = *position_ms;
            state.duration_ms = *duration_ms;
            MprisEffect::Position { seeked }
        }
    }
}

/// MPRIS `Play`: no-op unless paused or stopped.
#[cfg(any(target_os = "linux", test))]
pub fn control_for_play(state: &MprisState) -> Option<ControlCommand> {
    (state.status != PlayState::Playing).then_some(ControlCommand::PlayPause)
}

/// MPRIS `Pause`: no-op unless playing.
#[cfg(any(target_os = "linux", test))]
pub fn control_for_pause(state: &MprisState) -> Option<ControlCommand> {
    (state.status == PlayState::Playing).then_some(ControlCommand::PlayPause)
}

/// MPRIS `Stop`: the engine has no separate stop state, so stop pauses and
/// rewinds to the start, and the snapshot reports `Stopped` from now on (see
/// [`MprisState::stopped`]). The queue and metadata stay, so `Play` resumes
/// the same track from 0. Returns the engine commands to run, in order.
#[cfg(any(target_os = "linux", test))]
pub fn request_stop(state: &mut MprisState) -> Vec<ControlCommand> {
    if state.track.is_none() {
        return Vec::new();
    }
    let mut commands = Vec::new();
    if state.status == PlayState::Playing {
        commands.push(ControlCommand::PlayPause);
    }
    commands.push(ControlCommand::Seek(0));
    state.stopped = true;
    state.status = PlayState::Stopped;
    state.position_ms = 0;
    commands
}

/// MPRIS relative `Seek` offset -> absolute engine target, clamped to the
/// track bounds when the duration is known.
#[cfg(any(target_os = "linux", test))]
pub fn seek_target(state: &MprisState, offset_ms: i64) -> u64 {
    let target = (state.position_ms as i64).saturating_add(offset_ms).max(0) as u64;
    if state.duration_ms > 0 {
        target.min(state.duration_ms)
    } else {
        target
    }
}

/// `.desktop` ids MPRIS `DesktopEntry` may name, most specific first: the
/// deb/AppImage bundle's desktop file, the AUR package's (release identity),
/// and the handler entry the deep-link plugin writes for dev and AppImage
/// runs. Desktops resolve the player's name and icon from it.
#[cfg(any(target_os = "linux", test))]
pub const DESKTOP_ENTRIES: &[&str] = crate::identity::DESKTOP_ENTRIES;

/// The first desktop entry `installed` reports, else the bundle's name.
#[cfg(any(target_os = "linux", test))]
pub fn desktop_entry(installed: impl Fn(&str) -> bool) -> &'static str {
    DESKTOP_ENTRIES
        .iter()
        .copied()
        .find(|name| installed(name))
        .unwrap_or(DESKTOP_ENTRIES[0])
}

/// D-Bus object path for `mpris:trackid`, built from the ref. Object-path
/// elements may contain only `[A-Za-z0-9_]` and may not start with a digit,
/// hence the `t` prefix and `_xx` escapes for every other byte (the source
/// colon included). `tidal:77646170` becomes `/com/oxitide/track/ttidal_3a77646170`.
#[cfg(any(target_os = "linux", test))]
pub fn track_path(track_id: &TrackRef) -> String {
    let mut encoded = String::with_capacity(track_id.as_str().len() * 2 + 1);
    encoded.push('t');
    for byte in track_id.as_str().bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'_' {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("_{byte:02x}"));
        }
    }
    format!("/com/oxitide/track/{encoded}")
}

#[cfg(not(any(windows, target_os = "linux")))]
mod stub {
    use std::sync::mpsc;

    use oxitide_audio::engine::Engine;

    use super::{SessionSender, SessionUpdate};

    pub struct MediaSession {
        tx: mpsc::SyncSender<SessionUpdate>,
    }

    impl MediaSession {
        pub fn spawn(_engine: Engine, _hwnd: isize, _enabled: bool) -> Result<Self, String> {
            let (tx, _rx) = mpsc::sync_channel(1);
            Ok(MediaSession { tx })
        }

        pub fn sender(&self) -> SessionSender {
            SessionSender::new(self.tx.clone())
        }

        pub fn set_enabled(&self, _enabled: bool) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_audio::engine::PlaybackState;
    use oxitide_audio::output::OutputMode;
    use oxitide_audio::queue::{QueueItem, RepeatMode};
    use oxitide_core::{ArtRef, TrackRef};
    use oxitide_tidal::stream::Quality;

    fn item(track_id: u64, cover: Option<&str>) -> QueueItem {
        QueueItem {
            track_id: TrackRef::tidal(track_id),
            title: format!("Title {track_id}"),
            artist: "Artist".into(),
            album: "Album".into(),
            duration_secs: 200,
            cover: cover.and_then(ArtRef::from_legacy_str),
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    fn state(playing: bool, current: Option<QueueItem>) -> EngineEvent {
        EngineEvent::State(PlaybackState {
            playing,
            buffering: false,
            current,
            current_index: None,
            position_ms: 0,
            duration_ms: 0,
            volume: 1.0,
            volume_fixed: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            preferred_quality: Quality::Lossless,
            output_mode: OutputMode::Shared,
            bit_perfect: false,
            bit_perfect_notice: None,
            dsp_active: false,
            dsp_stages: Vec::new(),
            crossfade_ms: 0,
            last_transition: None,
            queue: Default::default(),
            queue_rev: 0,
            ended: false,
            stream: None,
            cast: None,
        })
    }

    fn art(text: &str) -> ArtRef {
        ArtRef::from_legacy_str(text).expect("test art ref")
    }

    #[test]
    fn a_thumbnail_path_becomes_a_file_url_with_its_characters_escaped() {
        let path = std::env::temp_dir().join("oxi tide").join("a0.jpg");
        let url = file_url(&path).expect("an absolute path");
        assert!(url.starts_with("file:///"), "{url}");
        assert!(url.contains("oxi%20tide"), "{url}");
        assert!(url.ends_with("a0.jpg"), "{url}");
        assert_eq!(file_url(std::path::Path::new("relative/a0.jpg")), None);
    }

    #[test]
    fn cover_url_handles_uuid_and_tidal_hosts() {
        let uuid = "2fa8b7a6-9d5b-4a1e-9f0a-4a1e9f0a4a1e";
        assert_eq!(
            cover_url(&art(uuid), 320).unwrap(),
            "https://resources.tidal.com/images/2fa8b7a6/9d5b/4a1e/9f0a/4a1e9f0a4a1e/320x320.jpg"
        );
        let cdn = "https://resources.tidal.com/images/ab/cd/750x750.jpg";
        assert_eq!(cover_url(&art(cdn), 320).as_deref(), Some(cdn));
        let images = "https://images.tidal.com/0/EIAFGIAF/CAEQ?token=abc";
        assert_eq!(cover_url(&art(images), 320).as_deref(), Some(images));
    }

    /// The shared rule must not let a hostile or foreign artwork value reach
    /// SMTC, MPRIS or Discord.
    #[test]
    fn cover_url_refuses_every_other_source_and_host() {
        for hostile in [
            "url:https://evil.example/x.jpg",
            "url:https://resources.tidal.com.evil.example/x.jpg",
            "url:https://resources.tidal.com/images/../x",
            "url:http://192.168.1.1/admin",
        ] {
            assert_eq!(
                cover_url(&ArtRef::parse(hostile).unwrap(), 320),
                None,
                "{hostile}"
            );
        }
        assert_eq!(
            cover_url(&ArtRef::parse("tidal:../../x").unwrap(), 320),
            None
        );
        assert_eq!(cover_url(&ArtRef::parse("local:abc").unwrap(), 320), None);
    }

    #[test]
    fn now_playing_emits_track_once() {
        let cover = "660f113b-e63f-4c2b-a021-33350ca6948b";
        let (updates, last) = plan(&EngineEvent::NowPlaying(Some(item(7, Some(cover)))), None);
        assert_eq!(last, Some(TrackRef::tidal(7)));
        assert_eq!(
            updates,
            vec![SessionUpdate::Track(Some(TrackMeta {
                track_id: TrackRef::tidal(7),
                title: "Title 7".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                duration_ms: 200_000,
                cover: Some(art(cover)),
            }))]
        );
        let (again, last) = plan(&EngineEvent::NowPlaying(Some(item(7, Some(cover)))), last);
        assert!(again.is_empty());
        assert_eq!(last, Some(TrackRef::tidal(7)));
    }

    #[test]
    fn now_playing_none_clears_and_stops() {
        let (updates, last) = plan(&EngineEvent::NowPlaying(None), Some(TrackRef::tidal(7)));
        assert_eq!(
            updates,
            vec![
                SessionUpdate::Track(None),
                SessionUpdate::Playback(PlayState::Stopped)
            ]
        );
        assert_eq!(last, None);
    }

    #[test]
    fn state_sets_playback_and_new_track_only() {
        let (updates, last) = plan(&state(true, Some(item(3, None))), None);
        assert_eq!(
            updates,
            vec![
                SessionUpdate::Track(Some(TrackMeta {
                    track_id: TrackRef::tidal(3),
                    title: "Title 3".into(),
                    artist: "Artist".into(),
                    album: "Album".into(),
                    duration_ms: 200_000,
                    cover: None,
                })),
                SessionUpdate::Playback(PlayState::Playing),
            ]
        );
        let (again, _) = plan(&state(false, Some(item(3, None))), last);
        assert_eq!(again, vec![SessionUpdate::Playback(PlayState::Paused)]);
    }

    /// A track from another source shows its metadata instead of a blank
    /// `Track(None)`, and its ref is the dedupe key.
    #[test]
    fn another_sources_track_is_shown_and_deduplicated_by_ref() {
        let mut local = item(3, None);
        local.track_id = TrackRef::new("local", "f3k9a").unwrap();
        let (updates, last) = plan(&EngineEvent::NowPlaying(Some(local.clone())), None);
        assert_eq!(last, Some(local.track_id.clone()));
        assert!(matches!(
            &updates[0],
            SessionUpdate::Track(Some(meta)) if meta.title == "Title 3" && meta.cover.is_none()
        ));
        let (again, _) = plan(&EngineEvent::NowPlaying(Some(local)), last.clone());
        assert!(again.is_empty());
        let (cleared, next) = plan(&EngineEvent::NowPlaying(None), last);
        assert_eq!(next, None);
        assert_eq!(cleared[0], SessionUpdate::Track(None));
    }

    #[test]
    fn state_without_current_is_stopped() {
        let (updates, last) = plan(&state(false, None), Some(TrackRef::tidal(3)));
        assert_eq!(
            updates,
            vec![
                SessionUpdate::Track(None),
                SessionUpdate::Playback(PlayState::Stopped)
            ]
        );
        assert_eq!(last, None);
    }

    #[test]
    fn position_is_clamped_to_duration() {
        let (updates, _) = plan(
            &EngineEvent::Position {
                position_ms: 250_000,
                duration_ms: 200_000,
                lead_ms: 0,
            },
            None,
        );
        assert_eq!(
            updates,
            vec![SessionUpdate::Position {
                position_ms: 200_000,
                duration_ms: 200_000
            }]
        );
        let (updates, _) = plan(
            &EngineEvent::Position {
                position_ms: 5,
                duration_ms: 0,
                lead_ms: 0,
            },
            None,
        );
        assert_eq!(
            updates,
            vec![SessionUpdate::Position {
                position_ms: 5,
                duration_ms: 0
            }]
        );
    }

    #[test]
    fn control_commands_map_to_engine_commands() {
        assert!(matches!(
            to_engine_cmd(ControlCommand::PlayPause),
            EngineCmd::PlayPause
        ));
        assert!(matches!(
            to_engine_cmd(ControlCommand::Next),
            EngineCmd::Next
        ));
        assert!(matches!(
            to_engine_cmd(ControlCommand::Prev),
            EngineCmd::Prev
        ));
        assert!(matches!(
            to_engine_cmd(ControlCommand::Seek(42)),
            EngineCmd::Seek(42)
        ));
    }

    fn meta(track_id: u64) -> TrackMeta {
        TrackMeta {
            track_id: TrackRef::tidal(track_id),
            title: format!("Title {track_id}"),
            artist: "Artist".into(),
            album: "Album".into(),
            duration_ms: 200_000,
            cover: Some(art("2fa8b7a6-9d5b-4a1e-9f0a-4a1e9f0a4a1e")),
        }
    }

    #[test]
    fn mpris_state_folds_track_playback_and_position() {
        let mut snapshot = MprisState::default();
        assert_eq!(
            apply_session_update(&mut snapshot, &SessionUpdate::Track(Some(meta(7))), 0),
            MprisEffect::Track
        );
        assert_eq!(
            snapshot.track.as_ref().unwrap().track_id,
            TrackRef::tidal(7)
        );
        assert_eq!(snapshot.duration_ms, 200_000);
        assert_eq!(snapshot.position_ms, 0);

        assert_eq!(
            apply_session_update(
                &mut snapshot,
                &SessionUpdate::Playback(PlayState::Playing),
                0
            ),
            MprisEffect::Playback
        );
        assert_eq!(snapshot.status, PlayState::Playing);

        assert_eq!(
            apply_session_update(
                &mut snapshot,
                &SessionUpdate::Position {
                    position_ms: 500,
                    duration_ms: 200_000
                },
                500,
            ),
            MprisEffect::Position { seeked: false }
        );
        assert_eq!(snapshot.position_ms, 500);
    }

    #[test]
    fn mpris_state_track_change_replaces_metadata_and_resets_position() {
        let mut snapshot = MprisState::default();
        apply_session_update(&mut snapshot, &SessionUpdate::Track(Some(meta(1))), 0);
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Position {
                position_ms: 60_000,
                duration_ms: 200_000,
            },
            0,
        );
        assert_eq!(
            apply_session_update(&mut snapshot, &SessionUpdate::Track(Some(meta(2))), 0),
            MprisEffect::Track
        );
        let track = snapshot.track.expect("track");
        assert_eq!(track.track_id, TrackRef::tidal(2));
        assert_eq!(snapshot.position_ms, 0);
        assert_eq!(snapshot.duration_ms, 200_000);
    }

    #[test]
    fn mpris_state_flags_external_seeks_but_not_progress_or_pauses() {
        let mut snapshot = MprisState::default();
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Playing),
            0,
        );
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Position {
                position_ms: 10_000,
                duration_ms: 200_000,
            },
            0,
        );
        // 600 ms later, 10.6 s of progress is not a seek.
        assert_eq!(
            apply_session_update(
                &mut snapshot,
                &SessionUpdate::Position {
                    position_ms: 10_600,
                    duration_ms: 200_000
                },
                600,
            ),
            MprisEffect::Position { seeked: false }
        );
        // A 50 s jump forward while playing is an external seek.
        assert_eq!(
            apply_session_update(
                &mut snapshot,
                &SessionUpdate::Position {
                    position_ms: 60_000,
                    duration_ms: 200_000
                },
                600,
            ),
            MprisEffect::Position { seeked: true }
        );
        // A paused gap resumes where it left off: not a seek.
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Paused),
            0,
        );
        assert_eq!(
            apply_session_update(
                &mut snapshot,
                &SessionUpdate::Position {
                    position_ms: 60_000,
                    duration_ms: 200_000
                },
                5_000,
            ),
            MprisEffect::Position { seeked: false }
        );
    }

    #[test]
    fn mpris_seek_target_clamps_to_the_track() {
        let snapshot = MprisState {
            track: None,
            status: PlayState::Playing,
            position_ms: 30_000,
            duration_ms: 200_000,
            stopped: false,
        };
        assert_eq!(seek_target(&snapshot, -45_000), 0);
        assert_eq!(seek_target(&snapshot, 10_000), 40_000);
        assert_eq!(seek_target(&snapshot, 500_000), 200_000);
        let unknown = MprisState {
            duration_ms: 0,
            ..snapshot
        };
        assert_eq!(seek_target(&unknown, 500_000), 530_000);
    }

    #[test]
    fn mpris_controls_gate_on_playback_state() {
        let playing = MprisState {
            status: PlayState::Playing,
            ..Default::default()
        };
        let paused = MprisState {
            status: PlayState::Paused,
            ..Default::default()
        };
        assert_eq!(control_for_play(&playing), None);
        assert_eq!(control_for_pause(&playing), Some(ControlCommand::PlayPause));
        assert_eq!(control_for_play(&paused), Some(ControlCommand::PlayPause));
        assert_eq!(control_for_pause(&paused), None);
    }

    #[test]
    fn mpris_stop_pauses_rewinds_and_reports_stopped() {
        let mut playing = MprisState {
            track: Some(meta(1)),
            status: PlayState::Playing,
            position_ms: 60_000,
            duration_ms: 200_000,
            stopped: false,
        };
        assert_eq!(
            request_stop(&mut playing),
            vec![ControlCommand::PlayPause, ControlCommand::Seek(0)]
        );
        assert_eq!(playing.status, PlayState::Stopped);
        assert_eq!(playing.position_ms, 0);
        assert!(
            playing.track.is_some(),
            "stop keeps the track so Play resumes it"
        );

        let mut paused = MprisState {
            status: PlayState::Paused,
            stopped: false,
            ..playing.clone()
        };
        assert_eq!(request_stop(&mut paused), vec![ControlCommand::Seek(0)]);

        let mut empty = MprisState::default();
        assert!(request_stop(&mut empty).is_empty());
        assert!(!empty.stopped);
    }

    #[test]
    fn mpris_stopped_survives_the_engines_pause_until_play() {
        let mut snapshot = MprisState {
            track: Some(meta(1)),
            status: PlayState::Playing,
            ..Default::default()
        };
        request_stop(&mut snapshot);
        // The engine reports the pause the stop issued: still Stopped.
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Paused),
            0,
        );
        assert_eq!(snapshot.status, PlayState::Stopped);
        assert_eq!(control_for_play(&snapshot), Some(ControlCommand::PlayPause));
        // Play resumes: the stop is over.
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Playing),
            0,
        );
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Paused),
            0,
        );
        assert_eq!(snapshot.status, PlayState::Paused);

        // A track change also ends it.
        request_stop(&mut snapshot);
        apply_session_update(&mut snapshot, &SessionUpdate::Track(Some(meta(2))), 0);
        apply_session_update(
            &mut snapshot,
            &SessionUpdate::Playback(PlayState::Paused),
            0,
        );
        assert_eq!(snapshot.status, PlayState::Paused);
    }

    #[test]
    fn mpris_desktop_entry_follows_the_installed_package() {
        let bundle = crate::identity::DESKTOP_ENTRIES[0];
        let package = crate::identity::DESKTOP_ENTRIES[1];
        let handler = crate::identity::DESKTOP_ENTRIES[2];
        assert_eq!(
            desktop_entry(|name| name == bundle || name == package),
            bundle
        );
        assert_eq!(desktop_entry(|name| name == package), package);
        assert_eq!(desktop_entry(|name| name == handler), handler);
        assert_eq!(desktop_entry(|_| false), bundle);
    }

    #[test]
    fn mpris_track_path_is_a_valid_dbus_object_path() {
        assert_eq!(
            track_path(&TrackRef::tidal(7)),
            "/com/oxitide/track/ttidal_3a7"
        );
        assert_eq!(
            track_path(&TrackRef::new("local", "f3k9a/2:7").unwrap()),
            "/com/oxitide/track/tlocal_3af3k9a_2f2_3a7"
        );
        assert_eq!(
            track_path(&TrackRef::tidal(u64::MAX)),
            "/com/oxitide/track/ttidal_3a18446744073709551615"
        );
    }
}
