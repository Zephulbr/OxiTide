//! The cast's Tauri glue: the window's events, the quit (TC-D3), the exit (TC-D10) and the
//! startup reattach (TC-D11). The decisions are the controller's (`controller.rs`); this
//! file only reaches the window, the config and the app's exit.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use super::controller::{
    CastContext, CastPromptDto, CastStatusDto, CastUi, QuitChoice, QuitStep, EXIT_BUDGET,
    QUIT_BUDGET,
};
use super::log::StopReason;
use crate::config::ConnectOnQuit;
use crate::state::AppState;

pub const CAST_CHANGED_EVENT: &str = "cast_changed";
pub const CAST_REATTACH_OFFER_EVENT: &str = "cast_reattach_offer";
pub const CAST_QUIT_ASK_EVENT: &str = "cast_quit_ask";

/// How long the startup reattach waits for TIDAL's session (`auth_restore`) before it
/// leaves `cast.json` for the next start.
const CLIENT_WAIT: Duration = Duration::from_secs(60);

/// A quit's *Stop the device* is running; the app exits when it is done.
static STOPPING_FOR_QUIT: AtomicBool = AtomicBool::new(false);

/// The window as the controller's [`CastUi`].
struct Window(AppHandle);

impl CastUi for Window {
    fn status(&self, status: &CastStatusDto) {
        let _ = self.0.emit(CAST_CHANGED_EVENT, status);
    }

    fn reattach_offer(&self, device_name: &str) {
        let _ = self.0.emit(
            CAST_REATTACH_OFFER_EVENT,
            CastPromptDto {
                device_name: device_name.to_string(),
            },
        );
    }

    fn quit_ask(&self, device_name: &str) {
        // The window first: the dialog is in it.
        crate::window::show_main(&self.0);
        let _ = self.0.emit(
            CAST_QUIT_ASK_EVENT,
            CastPromptDto {
                device_name: device_name.to_string(),
            },
        );
    }

    fn signed_out(&self) {
        self.0.state::<AppState>().notify_session_expired();
    }
}

/// Setup: the controller's events go to the window.
pub fn install(app: &AppHandle) {
    app.state::<AppState>()
        .cast
        .controller
        .set_ui(Arc::new(Window(app.clone())));
}

/// What a cast command needs of the app now. In perf scenario S18 (`perf-cast` builds
/// only) the cast gets the fake's placeholder client instead of the account's, and
/// devices on (`crate::perf_cast`).
pub fn context(state: &AppState) -> CastContext {
    let config = state.config();
    let mut ctx = CastContext {
        engine: state.player().map(|player| player.engine.clone()),
        client: state.client.read().unwrap().clone(),
        show_devices: config.connect.show_devices,
        quality: config.streaming.quality.to_quality(),
    };
    if let Some(fake) = crate::perf_cast::active() {
        fake.apply(&mut ctx);
    }
    ctx
}

/// One place for every quit the user starts (the tray's Quit, a window close with
/// close-to-tray off): whether to go on quitting now. While casting it follows *When I
/// quit while casting*: *Ask* shows the window and the dialog (`cast_quit_ask`), *Stop*
/// stops the device first and then quits by itself, *Leave* leaves it playing.
pub fn may_quit(app: &AppHandle) -> bool {
    // A quit already stopping the device quits by itself; a second one must not cut
    // that stop short.
    if STOPPING_FOR_QUIT.load(Ordering::SeqCst) {
        return false;
    }
    let state = app.state::<AppState>();
    let on_quit = state.config().connect.on_quit;
    let step = state.cast.controller.quit_step(on_quit);
    run(app, step)
}

/// `answer_cast_quit`: the dialog's answer, with "Don't ask again" (`remember`) setting
/// *When I quit while casting*.
pub fn answer(app: &AppHandle, choice: QuitChoice, remember: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    if let Some(on_quit) = remembered(choice, remember) {
        let mut config = state.config();
        config.connect.on_quit = on_quit;
        config.save()?;
        state.set_config(config);
    }
    let Some(step) = state.cast.controller.quit_answer(choice) else {
        return Ok(());
    };
    if STOPPING_FOR_QUIT.load(Ordering::SeqCst) {
        return Ok(());
    }
    if run(app, step) {
        crate::save_window_state(app);
        app.exit(0);
    }
    Ok(())
}

/// The setting "Don't ask again" stores with an answer (`Cancel` stores nothing).
fn remembered(choice: QuitChoice, remember: bool) -> Option<ConnectOnQuit> {
    match choice {
        _ if !remember => None,
        QuitChoice::Stop => Some(ConnectOnQuit::Stop),
        QuitChoice::Leave => Some(ConnectOnQuit::Leave),
        QuitChoice::Cancel => None,
    }
}

/// Runs a quit step; whether the caller quits now.
fn run(app: &AppHandle, step: QuitStep) -> bool {
    let state = app.state::<AppState>();
    match step {
        QuitStep::Exit => true,
        QuitStep::Ask(device) => {
            Window(app.clone()).quit_ask(&device);
            false
        }
        QuitStep::Leave => {
            state.cast.controller.stop(true, StopReason::LeftPlaying);
            true
        }
        QuitStep::Stop => {
            // `end_now` waits for the device: off the main thread, then the quit.
            if STOPPING_FOR_QUIT.swap(true, Ordering::SeqCst) {
                return false;
            }
            let app = app.clone();
            let spawned = std::thread::Builder::new()
                .name("oxitide-cast-quit".into())
                .spawn(move || {
                    app.state::<AppState>()
                        .cast
                        .controller
                        .end_now(QUIT_BUDGET, StopReason::Quit);
                    app.exit(0);
                });
            // Without a thread, the exit's own stop (`run_exit_work`) does it.
            if spawned.is_err() {
                STOPPING_FOR_QUIT.store(false, Ordering::SeqCst);
                return true;
            }
            false
        }
    }
}

/// `run_exit_work` (TC-D10): an exit that cannot ask (the updater's install, an OS
/// shutdown or log-off, any exit that skipped the quit's own stop) stops the cast within
/// its 300 ms. Called from the main thread or the updater's task, never the cast runtime.
pub fn stop_for_exit(state: &AppState) {
    state.cast.controller.end_now(EXIT_BUDGET, StopReason::Exit);
}

/// At the end of the startup thread's work (`startup_background_done`): only when
/// `cast.json` exists (spec §7), a task that waits for TIDAL's session, then deletes the
/// queues left over and looks for the device (TC-D11).
pub fn spawn_startup(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.cast.controller.has_saved_cast() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let client = async {
            if state.wait_for_player().await.is_err() {
                return None;
            }
            let until = tokio::time::Instant::now() + CLIENT_WAIT;
            loop {
                if let Some(client) = state.client.read().unwrap().clone() {
                    return Some(client);
                }
                if tokio::time::Instant::now() >= until {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        let show_devices = state.config().connect.show_devices;
        state.cast.controller.startup(client, show_devices).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dont_ask_again_stores_the_answer_but_never_cancel() {
        assert_eq!(
            remembered(QuitChoice::Stop, true),
            Some(ConnectOnQuit::Stop)
        );
        assert_eq!(
            remembered(QuitChoice::Leave, true),
            Some(ConnectOnQuit::Leave)
        );
        assert_eq!(remembered(QuitChoice::Cancel, true), None);
        for choice in [QuitChoice::Stop, QuitChoice::Leave, QuitChoice::Cancel] {
            assert_eq!(remembered(choice, false), None);
        }
        // The wire's words.
        for (text, choice) in [
            ("stop", QuitChoice::Stop),
            ("leave", QuitChoice::Leave),
            ("cancel", QuitChoice::Cancel),
        ] {
            assert_eq!(
                serde_json::from_value::<QuitChoice>(serde_json::json!(text)).unwrap(),
                choice
            );
        }
    }

    #[test]
    fn the_status_has_the_shared_wire_shape() {
        use super::super::controller::{CastNoticeDto, CastPhaseDto, CastTargetDto};
        let status = CastStatusDto {
            phase: CastPhaseDto::Reconnecting,
            device: Some(CastTargetDto {
                id: "fake-device-0001".into(),
                name: "Living room".into(),
            }),
            notice: Some(CastNoticeDto {
                code: "local_skipped",
                device_name: "Living room".into(),
                count: Some(2),
            }),
            reattach_offer: None,
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "phase": "reconnecting",
                "device": {"id": "fake-device-0001", "name": "Living room"},
                "notice": {"code": "local_skipped", "device_name": "Living room", "count": 2},
                "reattach_offer": null,
            })
        );
        assert_eq!(
            serde_json::to_value(CastPromptDto {
                device_name: "Living room".into()
            })
            .unwrap(),
            serde_json::json!({"device_name": "Living room"})
        );
        assert_eq!(
            serde_json::to_value(super::super::controller::RemoteCastDevice {
                id: "a".into(),
                name: "A".into(),
                found: false,
            })
            .unwrap(),
            serde_json::json!({"id": "a", "name": "A", "found": false})
        );
    }
}
