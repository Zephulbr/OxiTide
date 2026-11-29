//! The cast's Tauri glue: the window's events, the quit (TC-D3), the exit (TC-D10) and the
//! startup reattach (TC-D11). The decisions are the controller's (`controller.rs`); this
//! file only reaches the window, the config and the app's exit.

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

/// What a cast command needs of the app now.
pub fn context(state: &AppState) -> CastContext {
    let config = state.config();
    CastContext {
        engine: state.player().map(|player| player.engine.clone()),
        client: state.client.read().unwrap().clone(),
        show_devices: config.connect.show_devices,
        quality: config.streaming.quality.to_quality(),
    }
}

/// One place for every quit the user starts (the tray's Quit, a window close with
/// close-to-tray off): whether to go on quitting now. While casting it follows *When I
/// quit while casting*: *Ask* shows the window and the dialog (`cast_quit_ask`), *Stop*
/// stops the device first and then quits by itself, *Leave* leaves it playing.
pub fn may_quit(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let on_quit = state.config().connect.on_quit;
    let step = state.cast.controller.quit_step(on_quit);
    run(app, step)
}

/// `answer_cast_quit`: the dialog's answer, with "Don't ask again" (`remember`) setting
/// *When I quit while casting*.
pub fn answer(app: &AppHandle, choice: QuitChoice, remember: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    if remember {
        let on_quit = match choice {
            QuitChoice::Stop => Some(ConnectOnQuit::Stop),
            QuitChoice::Leave => Some(ConnectOnQuit::Leave),
            QuitChoice::Cancel => None,
        };
        if let Some(on_quit) = on_quit {
            let mut config = state.config();
            config.connect.on_quit = on_quit;
            config.save()?;
            state.set_config(config);
        }
    }
    let Some(step) = state.cast.controller.quit_answer(choice) else {
        return Ok(());
    };
    if run(app, step) {
        crate::save_window_state(app);
        app.exit(0);
    }
    Ok(())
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
            spawned.is_err()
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
