//! Linux MPRIS media controls (spec §4.3). This is the only D-Bus code; the
//! session-update fold, seek classification, and control gating live in
//! `media_controls.rs` so they are unit-tested on Windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mpris_server::zbus;
use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId};
use oxitide_audio::engine::Engine;

use oxitide_audio::engine::EngineCmd;

use oxitide_local::audio_key::LOCAL_SOURCE_KEY;

use super::{
    apply_session_update, control_for_pause, control_for_play, cover_url, desktop_entry, file_url,
    request_stop, seek_target, to_engine_cmd, track_path, ControlCommand, MprisEffect, MprisState,
    PlayState, SessionSender, SessionUpdate, TrackMeta,
};
use crate::local_art;

const CHANNEL_CAPACITY: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const THUMBNAIL_SIZE: u32 = 320;
/// A local cover's thumbnail for MPRIS (V2-D30).
const LOCAL_THUMBNAIL_SIZE: u32 = 640;
const BUS_NAME_SUFFIX: &str = crate::identity::MPRIS_BUS_SUFFIX;
const IDENTITY: &str = crate::identity::PRODUCT_NAME;

/// Adapter-originated MPRIS signals, drained by the async loop so the sync
/// method callbacks never need to await.
enum AdapterEffect {
    Seeked(u64),
    /// The snapshot's playback status changed outside a session update (Stop).
    Status,
    /// A local cover's thumbnail was made after its track had gone out without art.
    /// The art is sent only while `track` is still the playing track.
    Art {
        track: oxitide_core::TrackRef,
        url: String,
    },
}

pub struct MediaSession {
    tx: Option<SyncSender<SessionUpdate>>,
    enabled: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MediaSession {
    pub fn spawn(engine: Engine, enabled: bool, raise: tauri::AppHandle) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<SessionUpdate>(CHANNEL_CAPACITY);
        let flag = Arc::new(AtomicBool::new(enabled));
        let worker_flag = flag.clone();
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();
        let handle = std::thread::Builder::new()
            .name("oxitide-mpris".into())
            .spawn(move || worker(engine, raise, rx, worker_flag, worker_shutdown))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx: Some(tx),
            enabled: flag,
            shutdown,
            handle: Some(handle),
        })
    }

    pub fn sender(&self) -> SessionSender {
        SessionSender::new(self.tx.as_ref().expect("live sender").clone())
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker(
    engine: Engine,
    raise: tauri::AppHandle,
    rx: Receiver<SessionUpdate>,
    enabled: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            tracing::warn!("MPRIS disabled: {e}");
            enabled.store(false, Ordering::Relaxed);
            return;
        }
    };
    let failure = enabled.clone();
    let local_set = tokio::task::LocalSet::new();
    let serve = local_set.run_until(serve(engine, raise, rx, enabled, shutdown));
    if let Err(e) = runtime.block_on(serve) {
        tracing::warn!("MPRIS stopped: {e}");
        failure.store(false, Ordering::Relaxed);
    }
}

async fn serve(
    engine: Engine,
    raise: tauri::AppHandle,
    rx: Receiver<SessionUpdate>,
    enabled: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
) -> zbus::Result<()> {
    let player = Player::builder(BUS_NAME_SUFFIX)
        .can_play(true)
        .can_pause(true)
        .can_go_previous(true)
        .can_go_next(true)
        .build()
        .await?;
    let state = Arc::new(Mutex::new(MprisState::default()));
    let (effect_tx, effect_rx) = mpsc::channel::<AdapterEffect>();
    connect(&player, &engine, &raise, &state, &effect_tx, &enabled);
    tokio::task::spawn_local(player.run());
    player.set_identity(IDENTITY).await?;
    player
        .set_desktop_entry(desktop_entry(desktop_file_installed))
        .await?;
    player.set_can_raise(true).await?;
    player.set_can_seek(true).await?;
    player
        .set_volume(engine.state().shown_volume() as f64)
        .await?;

    let mut shown = true;
    let mut last_position_at = Instant::now();
    while !shutdown.load(Ordering::Relaxed) {
        let want = enabled.load(Ordering::Relaxed);
        if want != shown {
            set_enabled(&player, want, &state, &effect_tx).await;
            shown = want;
            last_position_at = Instant::now();
        }
        while let Ok(update) = rx.try_recv() {
            let elapsed_ms = last_position_at.elapsed().as_millis() as u64;
            let effect = {
                let mut snapshot = state.lock().unwrap();
                apply_session_update(&mut snapshot, &update, elapsed_ms)
            };
            last_position_at = Instant::now();
            if want {
                push_effect(&player, &state, &effect_tx, effect).await?;
                if effect == MprisEffect::Playback {
                    // Every engine `State` (a volume change included) arrives
                    // as a playback update; mirror the volume from it so the
                    // property follows the app, the phone, and hotkeys.
                    player
                        .set_volume(engine.state().shown_volume() as f64)
                        .await?;
                }
            }
        }
        while let Ok(effect) = effect_rx.try_recv() {
            if want {
                match effect {
                    AdapterEffect::Seeked(position_ms) => {
                        let position = Time::from_millis(position_ms as i64);
                        player.set_position(position);
                        player.seeked(position).await?;
                    }
                    AdapterEffect::Status => {
                        push_effect(&player, &state, &effect_tx, MprisEffect::Playback).await?;
                    }
                    AdapterEffect::Art { track, url } => {
                        let current = state.lock().unwrap().track.clone();
                        if let Some(current) = current.filter(|current| current.track_id == track) {
                            player
                                .set_metadata(track_metadata(&current, Some(url)))
                                .await?;
                        }
                    }
                }
            }
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    Ok(())
}

async fn push_effect(
    player: &Player,
    state: &Mutex<MprisState>,
    effects: &mpsc::Sender<AdapterEffect>,
    effect: MprisEffect,
) -> zbus::Result<()> {
    match effect {
        MprisEffect::Track => {
            let track = state.lock().unwrap().track.clone();
            let metadata = match &track {
                Some(track) => track_metadata(track, track_art(track, effects).await),
                None => empty_metadata(),
            };
            player.set_metadata(metadata).await?;
            player.set_position(Time::ZERO);
            player.seeked(Time::ZERO).await?;
        }
        MprisEffect::Playback => {
            let status = {
                let snapshot = state.lock().unwrap();
                status_of(snapshot.status)
            };
            player.set_playback_status(status).await?;
        }
        MprisEffect::Position { seeked } => {
            let position = {
                let snapshot = state.lock().unwrap();
                Time::from_millis(snapshot.position_ms as i64)
            };
            player.set_position(position);
            if seeked {
                player.seeked(position).await?;
            }
        }
    }
    Ok(())
}

async fn set_enabled(
    player: &Player,
    enabled: bool,
    state: &Mutex<MprisState>,
    effects: &mpsc::Sender<AdapterEffect>,
) {
    let _ = player.set_can_play(enabled).await;
    let _ = player.set_can_pause(enabled).await;
    let _ = player.set_can_seek(enabled).await;
    let _ = player.set_can_go_next(enabled).await;
    let _ = player.set_can_go_previous(enabled).await;
    let _ = player.set_can_raise(enabled).await;
    if enabled {
        let snapshot = state.lock().unwrap().clone();
        let metadata = match &snapshot.track {
            Some(track) => track_metadata(track, track_art(track, effects).await),
            None => empty_metadata(),
        };
        let _ = player.set_metadata(metadata).await;
        let _ = player.set_playback_status(status_of(snapshot.status)).await;
        player.set_position(Time::from_millis(snapshot.position_ms as i64));
    } else {
        let _ = player.set_metadata(empty_metadata()).await;
        let _ = player.set_playback_status(PlaybackStatus::Stopped).await;
    }
}

fn connect(
    player: &Player,
    engine: &Engine,
    raise: &tauri::AppHandle,
    state: &Arc<Mutex<MprisState>>,
    effects: &mpsc::Sender<AdapterEffect>,
    enabled: &Arc<AtomicBool>,
) {
    {
        let engine = engine.clone();
        let enabled = enabled.clone();
        player.connect_play_pause(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let _ = engine.handle(to_engine_cmd(ControlCommand::PlayPause));
        });
    }
    {
        let engine = engine.clone();
        let state = state.clone();
        let enabled = enabled.clone();
        player.connect_play(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            dispatch_gated(&engine, &state, control_for_play);
        });
    }
    {
        let engine = engine.clone();
        let state = state.clone();
        let enabled = enabled.clone();
        player.connect_pause(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            dispatch_gated(&engine, &state, control_for_pause);
        });
    }
    {
        let engine = engine.clone();
        let state = state.clone();
        let effects = effects.clone();
        let enabled = enabled.clone();
        player.connect_stop(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let commands = request_stop(&mut state.lock().unwrap());
            if commands.is_empty() {
                return;
            }
            for command in commands {
                let _ = engine.handle(to_engine_cmd(command));
            }
            let _ = effects.send(AdapterEffect::Seeked(0));
            let _ = effects.send(AdapterEffect::Status);
        });
    }
    {
        let engine = engine.clone();
        let enabled = enabled.clone();
        player.connect_set_volume(move |_, volume| {
            if !enabled.load(Ordering::Relaxed) || !volume.is_finite() {
                return;
            }
            // Not persisted, like the phone remote's volume: the app's own
            // slider stays the one that writes the config. The engine's
            // `State` reply sets the property (see `serve`).
            let _ = engine.handle(EngineCmd::SetVolume(volume.clamp(0.0, 1.0) as f32));
        });
    }
    {
        let engine = engine.clone();
        let enabled = enabled.clone();
        player.connect_next(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let _ = engine.handle(to_engine_cmd(ControlCommand::Next));
        });
    }
    {
        let engine = engine.clone();
        let enabled = enabled.clone();
        player.connect_previous(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let _ = engine.handle(to_engine_cmd(ControlCommand::Prev));
        });
    }
    {
        let engine = engine.clone();
        let state = state.clone();
        let effects = effects.clone();
        let enabled = enabled.clone();
        player.connect_seek(move |_player, offset| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let target = {
                let snapshot = state.lock().unwrap();
                seek_target(&snapshot, offset.as_millis())
            };
            issue_seek(&engine, &state, &effects, target);
        });
    }
    {
        let engine = engine.clone();
        let state = state.clone();
        let effects = effects.clone();
        let enabled = enabled.clone();
        player.connect_set_position(move |_player, track_id, position| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let current = {
                let snapshot = state.lock().unwrap();
                snapshot.track.as_ref().map(|track| track.track_id.clone())
            };
            if current.as_ref().map(track_path).as_deref() != Some(track_id.as_str()) {
                return;
            }
            issue_seek(
                &engine,
                &state,
                &effects,
                position.as_millis().max(0) as u64,
            );
        });
    }
    {
        let raise = raise.clone();
        let enabled = enabled.clone();
        player.connect_raise(move |_| {
            if !enabled.load(Ordering::Relaxed) {
                return;
            }
            let app = raise.clone();
            let window_handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                crate::window::show_main(&window_handle);
            });
        });
    }
}

fn dispatch_gated(
    engine: &Engine,
    state: &Mutex<MprisState>,
    pick: fn(&MprisState) -> Option<ControlCommand>,
) {
    let command = {
        let snapshot = state.lock().unwrap();
        pick(&snapshot)
    };
    if let Some(command) = command {
        let _ = engine.handle(to_engine_cmd(command));
    }
}

fn issue_seek(
    engine: &Engine,
    state: &Mutex<MprisState>,
    effects: &mpsc::Sender<AdapterEffect>,
    target_ms: u64,
) {
    {
        let mut snapshot = state.lock().unwrap();
        snapshot.position_ms = target_ms;
    }
    let _ = engine.handle(to_engine_cmd(ControlCommand::Seek(target_ms)));
    let _ = effects.send(AdapterEffect::Seeked(target_ms));
}

fn track_metadata(track: &TrackMeta, art: Option<String>) -> Metadata {
    let mut builder = Metadata::builder()
        .trackid(track_id(&track.track_id))
        .title(track.title.clone())
        .artist([track.artist.clone()])
        .album(track.album.clone())
        .length(Time::from_millis(track.duration_ms as i64));
    if let Some(url) = art {
        builder = builder.art_url(url);
    }
    builder.build()
}

/// The `mpris:artUrl` a track's metadata carries now. A local cover whose thumbnail
/// is cached is known at once. One whose thumbnail has to be made is not: it is made
/// in the background, and its URL follows as `AdapterEffect::Art`, so the track goes
/// out without art and its text never waits for the thumbnail. A thumbnail that
/// cannot be made leaves the track without art.
async fn track_art(track: &TrackMeta, effects: &mpsc::Sender<AdapterEffect>) -> Option<String> {
    let cover = track.cover.as_ref()?;
    if !cover.is_source(LOCAL_SOURCE_KEY) {
        return cover_url(cover, THUMBNAIL_SIZE);
    }
    let covers = local_art::shared()?;
    if let Some(path) = covers.cached_path(cover, LOCAL_THUMBNAIL_SIZE).await {
        return file_url(&path);
    }
    let (cover, track_ref, effects) = (cover.clone(), track.track_id.clone(), effects.clone());
    tokio::task::spawn_local(async move {
        if let Ok(path) = covers.thumbnail_path(&cover, LOCAL_THUMBNAIL_SIZE).await {
            if let Some(url) = file_url(&path) {
                let _ = effects.send(AdapterEffect::Art {
                    track: track_ref,
                    url,
                });
            }
        }
    });
    None
}

/// Whether `{name}.desktop` is installed in an XDG `applications` directory
/// (`$XDG_DATA_HOME`, then `$XDG_DATA_DIRS`, with the spec's defaults).
fn desktop_file_installed(name: &str) -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/share"))
        });
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    home.into_iter()
        .chain(
            system
                .split(':')
                .filter(|dir| !dir.is_empty())
                .map(std::path::PathBuf::from),
        )
        .any(|dir| {
            dir.join("applications")
                .join(format!("{name}.desktop"))
                .is_file()
        })
}

fn empty_metadata() -> Metadata {
    Metadata::builder().trackid(TrackId::NO_TRACK).build()
}

fn track_id(track_id: &oxitide_core::TrackRef) -> TrackId {
    TrackId::try_from(track_path(track_id)).unwrap_or(TrackId::NO_TRACK)
}

fn status_of(state: PlayState) -> PlaybackStatus {
    match state {
        PlayState::Playing => PlaybackStatus::Playing,
        PlayState::Paused => PlaybackStatus::Paused,
        PlayState::Stopped => PlaybackStatus::Stopped,
    }
}
