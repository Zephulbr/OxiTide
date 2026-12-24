#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod album_dates;
mod analysis;
mod artwork;
mod autoplay;
mod background;
mod cast;
mod commands;
mod config;
mod desktop_tone;
mod device_caps;
mod diagnostics;
mod discord;
mod engine_events;
mod fetched_art;
mod field_log;
// 1.x's going-back gate (1.2.1, BK-D1). Carried from the forward merge, but the
// gate never runs here: `main()` does not call it (a migrate.rs test checks).
// 2.0 takes the set-aside data back instead (`migrate.rs`, BK-D5), which uses
// this module's folder names and finishes a run 1.x did not.
#[allow(dead_code)]
mod going_back;
mod history;
mod hotkeys;
mod identity;
mod import;
mod launch;
mod library;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_display;
mod local_art;
mod lrc;
mod lyrics;
mod material;
mod media_controls;
mod meter;
mod migrate;
mod mixes;
mod palette;
mod panic_log;
pub mod perf;
mod perf_cast;
mod player;
mod position_feed;
mod profile_art;
mod remote;
mod scheme;
mod scrobble;
mod session;
mod shell_text;
mod sources;
mod state;
mod system_accent;
mod system_clock;
#[cfg(test)]
mod test_dirs;
mod thread_priority;
mod thumbbar;
mod tidal_formats;
mod titlebar;
mod track_flags;
mod tray;
mod update_state;
mod updater;
mod webview_idle;
mod window;

use oxitide_tidal::auth;
use tauri::{Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use state::AppState;

/// The daily-rotated file writer, or `None` when the logs directory cannot be
/// created (the app then logs to the console only).
fn file_writer() -> Option<tracing_appender::non_blocking::NonBlocking> {
    let dir = config::logs_dir()?;
    if std::fs::create_dir_all(&dir).is_err() {
        eprintln!("file logging disabled: cannot create {}", dir.display());
        return None;
    }
    let appender = match tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(identity::LOG_PREFIX)
        .filename_suffix("log")
        .max_log_files(identity::LOG_FILES_KEPT)
        .build(&dir)
    {
        Ok(appender) => appender,
        Err(e) => {
            eprintln!("file logging disabled: {e}");
            return None;
        }
    };
    let (writer, guard) = tracing_appender::non_blocking(appender);
    // Kept for the process (the panic hook may drop it to flush).
    *panic_log::LOG_GUARD
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(guard);
    Some(writer)
}

/// Log targets that are never let past `info`, whatever `RUST_LOG` says: at debug
/// and trace tungstenite logs whole WebSocket frames (a Connect device's
/// `loadCloudQueue` and `updateServerInfo` carry the access token) and the
/// `Host:` header, the device's address (spec
/// `2026-11-25-oxitide-tidal-connect-design.md` §5.7; T56). Their `log` records
/// reach tracing with the record's own target, so this covers them too.
const FRAME_LOGGERS: &[&str] = &["tungstenite", "tokio_tungstenite"];

/// Whether `metadata` may pass the frame loggers' pin (see [`FRAME_LOGGERS`]).
fn frame_loggers_quiet(metadata: &tracing::Metadata<'_>) -> bool {
    let target = metadata.target();
    let pinned = FRAME_LOGGERS.iter().any(|logger| {
        target
            .strip_prefix(logger)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    });
    !pinned || *metadata.level() <= tracing::Level::INFO
}

/// The pin as a global filter, layered beside the `EnvFilter`: an event must pass both.
fn frame_logger_pin<S: tracing::Subscriber>() -> impl tracing_subscriber::Layer<S> {
    tracing_subscriber::filter::filter_fn(frame_loggers_quiet)
}

/// The console layer plus a daily-rotated file log; `RUST_LOG` overrides the
/// `info` default, except for the frame loggers' pin. The console layer keeps
/// its previous destination (`fmt` defaults to stdout). Warnings and errors
/// also reach the field log (a no-op when it is off), behind the same pin.
fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let registry = tracing_subscriber::registry()
        .with(filter)
        .with(frame_logger_pin())
        .with(field_log::FieldLayer)
        .with(tracing_subscriber::fmt::layer());
    match file_writer() {
        Some(writer) => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(writer),
            )
            .init(),
        None => registry.init(),
    }
}

/// Best-effort geometry save; called while the main window is closing.
pub(crate) fn save_window_state(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let mut config = state.config();
    window::capture(&window, &mut config);
    // Linux: GTK can report a stale size (L5); the compositor's last one wins.
    if cfg!(target_os = "linux") && !config.ui.window_maximized && state.pre_mini().is_none() {
        if let Some((width, height)) = state.last_size() {
            (config.ui.window_width, config.ui.window_height) = (width, height);
        }
    }
    let live = window::FullGeometry {
        width: config.ui.window_width,
        height: config.ui.window_height,
        x: config.ui.window_x,
        y: config.ui.window_y,
        maximized: config.ui.window_maximized,
    };
    let saved = window::geometry_to_save(state.pre_mini(), live);
    config.ui.window_width = saved.width;
    config.ui.window_height = saved.height;
    config.ui.window_x = saved.x;
    config.ui.window_y = saved.y;
    config.ui.window_maximized = saved.maximized;
    if let Err(e) = config.save() {
        tracing::warn!("failed to save window geometry: {e}");
    }
    state.set_config(config);
}

/// Complete a login from a `tidal://login/auth?code=…` URL. Ignores any other
/// deep link. Runs off the event thread; the result reaches the UI through both
/// the `auth://*` event and the buffered `auth_take_result`.
fn handle_deep_link(app: &tauri::AppHandle, raw: &str) {
    if auth::validate_redirect(raw).is_err() {
        tracing::debug!("ignoring non-login deep link: {raw}");
        return;
    }
    let app = app.clone();
    let url = raw.to_string();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        match commands::finish_login(&state, url).await {
            Ok(session) => {
                state.set_last_login(commands::LoginOutcome::Success(session.clone()));
                let _ = app.emit("auth://success", session);
            }
            Err(error) => {
                tracing::warn!("deep-link login failed: {error}");
                state.set_last_login(commands::LoginOutcome::Error(error.clone()));
                let _ = app.emit("auth://error", error);
            }
        }
    });
}

fn main() {
    // Before everything else: a command for the running app ends here (LX-D5).
    #[cfg(target_os = "linux")]
    launch::run_command();
    let _ = perf::install();
    // After the perf session (which turns it off), before logging (whose
    // warnings it records).
    let field_log_on = field_log::install();
    #[cfg(target_os = "linux")]
    {
        tray::set_application_name();
        linux::app_id::set_program_name();
    }
    init_logging();
    panic_log::install();
    if field_log_on {
        tracing::info!("field log -> {}", field_log::status().dir);
    }
    perf::mark("logging_ready");
    // Before anything reads the config: the preview root starts as a copy of
    // the 1.x data (V2-D4), and the release build's first run backs up and
    // migrates the 1.x data in place (V2-D16, M7). Each returns at once in the
    // other identity.
    import::run_at_startup();
    migrate::run_at_startup();
    // After the import and the migration, before anything can write it: a
    // config from an earlier run (1.x data counts) tells an update from a
    // fresh install for What's new (update flow spec, UF-D14).
    let had_config = config::config_path().is_some_and(|path| path.exists());
    let (config, config_problem) = config::Config::load_reporting();
    perf::mark("config_loaded");
    let state = AppState::default();
    state.set_config_problem(config_problem);
    *state.whats_new.lock().unwrap() =
        Some(update_state::startup(had_config, env!("CARGO_PKG_VERSION")));
    let (token_store, keyring_status) = oxitide_tidal::token_store::select_token_store_for(
        &oxitide_tidal::token_store::SystemKeyringProbe::new(identity::KEYRING_SERVICE),
        identity::KEYRING_SERVICE,
    );
    if !keyring_status.persistent {
        tracing::warn!(
            reason = %keyring_status.reason.as_deref().unwrap_or("unknown"),
            "OS keyring unavailable; secrets will last only for this session"
        );
    }
    state.set_token_store(token_store);
    state.set_keyring_status(keyring_status.clone());
    state.set_cache(player::build_cache(&config));
    state.set_cache_dir_at_start(config.cache.dir.trim().to_string());
    perf::mark("cache_ready");
    // One client (one connection pool and TLS setup) for the side services:
    // cover palettes, lyrics and scrobbling (Track 13). Clones share it.
    let services_http = oxitide_tidal::build_client(|builder| {
        builder
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(15))
            .pool_idle_timeout(std::time::Duration::from_secs(30))
    });
    // Local covers (V2-D30): their thumbnails live under the cache directory and are made
    // from the Local library. The protocol and the startup trim share this one service.
    let local_covers = match (state.sources.local(), config::default_cache_dir()) {
        (Some(local), Some(cache)) => {
            let covers = local_art::LocalArt::new(local, &cache);
            // Covers looked up for albums whose files have none (V2-D44).
            Some(std::sync::Arc::new(match config::data_root() {
                Some(root) => covers.with_fetched(fetched_art::store::in_data_root(&root)),
                None => covers,
            }))
        }
        _ => None,
    };
    if let Some(covers) = &local_covers {
        local_art::install(covers.clone());
    }
    let artwork = artwork::ArtworkService::new(
        services_http.clone(),
        "https://resources.tidal.com/images".into(),
        config::default_cache_dir()
            .unwrap_or_default()
            .join("palettes.json"),
    );
    state.set_artwork(match &local_covers {
        Some(covers) => artwork.with_local_art(covers.clone()),
        None => artwork,
    });
    state.set_lyrics(lyrics::LyricsService::new(
        services_http.clone(),
        "https://lrclib.net",
        config::default_cache_dir()
            .unwrap_or_default()
            .join("lyrics.json"),
    ));
    let scrobble_http = services_http;
    let (lastfm_key, lastfm_secret) = config.scrobbling.lastfm_credentials();
    let scrobbler = scrobble::ScrobblerService::new(
        scrobble_http,
        "https://ws.audioscrobbler.com/2.0/",
        "https://api.listenbrainz.org/1/",
        scrobble::credentials::select_credential_store(keyring_status.persistent),
        lastfm_key,
        lastfm_secret,
        config.scrobbling.lastfm_enabled,
        config.scrobbling.listenbrainz_enabled,
    );
    state.set_scrobbler(scrobbler.clone());
    perf::mark("services_ready");
    state.autoplay.set_enabled(config.playback.autoplay);
    // The cast log's switch only; its writer thread starts with the first event.
    state
        .cast
        .log
        .set_enabled(config.connect.cast_log_enabled());
    // The library folders are known before the first `get_sources`, so a
    // configured library never reads as `needs_setup` while it opens.
    if let Some(local) = state.sources.local() {
        local.set_roots(config.local.roots.clone());
        local.set_prefer_folder_art(config.local.prefer_folder_art);
    }
    state.set_config(config);
    let track_flags = std::sync::Arc::new(track_flags::TrackFlagsStore::start(
        track_flags::track_flags_path(),
    ));
    state.set_track_flags(track_flags.clone());
    if let Some(local) = state.sources.local() {
        local.set_flags(track_flags.clone());
    }
    if let Some(path) = session::session_path() {
        let saver = std::sync::Arc::new(session::SessionSaver::start(
            path,
            session::SESSION_DEBOUNCE,
        ));
        saver.set_flags(track_flags);
        state.set_session_saver(saver);
    }
    if let Some(path) = history::history_path() {
        let config = state.config();
        state.set_history(std::sync::Arc::new(history::HistoryStore::start(
            path,
            config.history.max_entries,
            config.history.enabled,
        )));
    }

    // A release build without its config overlay would carry the preview
    // identifier while writing the 1.x data root: refuse to start.
    let context = tauri::generate_context!();
    if context.config().identifier != identity::IDENTIFIER
        || context.config().product_name.as_deref() != Some(identity::PRODUCT_NAME)
    {
        panic!(
            "the Tauri config does not match this build's identity ({}, {}); release builds pass \
             --config crates/oxitide-app/tauri.identity-release.conf.json",
            identity::IDENTIFIER,
            identity::PRODUCT_NAME
        );
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // `oxitide-app --play-pause` and the like (Linux, LX-D5). On the main thread,
            // as the tray's actions are: the volume steps write the config.
            if let Some(action) = launch::command(&argv).filter(|_| cfg!(target_os = "linux")) {
                let handle = app.clone();
                if let Err(e) = app.run_on_main_thread(move || hotkeys::run(&handle, action)) {
                    tracing::warn!("a command could not run: {e}");
                }
                return;
            }
            field_log::note_second_launch();
            window::show_main(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        // Rust-side only (the Local folder picker, `pick_cache_dir`); no
        // `dialog:` permission in the capability, so the webview cannot open
        // dialogs itself.
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(hotkeys::handle)
                .build(),
        )
        .manage(state)
        .on_page_load(|webview, payload| {
            if webview.label() == "main"
                && payload.event() == tauri::webview::PageLoadEvent::Finished
            {
                window::first_show_gate(webview.app_handle(), window::FirstShow::PAGE_LOADED);
            }
        })
        .register_asynchronous_uri_scheme_protocol(local_art::SCHEME, {
            let covers = local_covers.clone();
            move |_context, request, responder| {
                #[cfg(target_os = "linux")]
                if request.uri().path().starts_with(linux::wallpaper::PATH) {
                    local_art::answer_picture(responder, {
                        let path = request.uri().path().to_owned();
                        move || linux::wallpaper::answer(&path)
                    });
                    return;
                }
                local_art::answer(covers.clone(), request, responder);
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            // Output devices come and go: the picker re-reads its list (spec
            // DP-D12). Windows only; callbacks cost nothing while idle.
            {
                let handle = handle.clone();
                oxitide_audio::devices::watch_devices(move || {
                    handle.state::<AppState>().device_caps.invalidate();
                    let _ = tauri::Emitter::emit(&handle, "output_devices_changed", ());
                });
            }
            if identity::REGISTERS_TIDAL_SCHEME {
                app.deep_link().on_open_url({
                    let handle = handle.clone();
                    move |event| {
                        for url in event.urls() {
                            handle_deep_link(&handle, url.as_str());
                        }
                    }
                });
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    for url in urls {
                        handle_deep_link(&handle, url.as_str());
                    }
                }
            }
            app.state::<AppState>().set_handle(app.handle().clone());
            // The cast's events go to the window (nothing runs until a cast does).
            cast::app::install(app.handle());
            field_log::set_app(app.handle());
            // An explicit saved language labels the tray from the start;
            // "system" waits for the UI's `set_shell_language`.
            shell_text::set_language(&app.state::<AppState>().config().ui.language);
            match tray::build(app.handle()) {
                Ok((icon, items)) => app.state::<AppState>().set_tray(icon, items),
                Err(e) => tracing::warn!("system tray unavailable: {e}"),
            }
            let config = app.state::<AppState>().config();
            if let Err(e) = hotkeys::register_all(app.handle(), &config.hotkeys) {
                tracing::warn!("global hotkeys unavailable: {e}");
            }
            #[cfg(target_os = "linux")]
            linux::shortcuts::start(app.handle(), &config.hotkeys);
            if let Some(scrobbler) = app.state::<AppState>().scrobbler() {
                let handle = app.handle().clone();
                scrobbler.set_status_sink(std::sync::Arc::new(move |status| {
                    let _ = tauri::Emitter::emit(&handle, "scrobble://status", status);
                }));
                let handle = app.handle().clone();
                scrobbler.set_auth_error_sink(std::sync::Arc::new(move |service| {
                    let _ = tauri::Emitter::emit(&handle, "scrobble://auth-error", service);
                }));
                let handle = app.handle().clone();
                scrobbler.set_scrobbled_sink(std::sync::Arc::new(move |track_id| {
                    let _ = tauri::Emitter::emit(&handle, "scrobble://scrobbled", track_id);
                }));
                scrobbler.start();
            }
            if let Some(window) = app.get_webview_window("main") {
                // Before the first show, so the system frame never flashes.
                titlebar::install(&window);
                webview_idle::install(&window);
                #[cfg(target_os = "linux")]
                linux_display::install(&window);
                thumbbar::install(&window);
                let config = app.state::<AppState>().config();
                if let Err(e) = window::apply(&window, &config) {
                    tracing::warn!("failed to apply window geometry: {e}");
                }
                if config.ui.start_in_mini {
                    // MP-D11: the stash keeps the saved full geometry (including
                    // a saved maximized state) so exiting mini restores it.
                    let stash = window::FullGeometry {
                        width: config.ui.window_width,
                        height: config.ui.window_height,
                        x: config.ui.window_x,
                        y: config.ui.window_y,
                        maximized: config.ui.window_maximized,
                    };
                    app.state::<AppState>().set_pre_mini(stash);
                    if let Err(e) = window::enter_mini(&window, stash) {
                        tracing::warn!("failed to start in mini player: {e}");
                    }
                } else if config.ui.zoom != crate::config::ZOOM_DEFAULT {
                    window::apply_zoom(&window, crate::config::clamp_zoom(config.ui.zoom));
                }
                // The boot colour behind the page, or Glass's material.
                material::install(&window);
                material::apply(&window, &config);
            }
            // Shown once the page has loaded too (on_page_load below), so the
            // window opens on the boot screen; the fallback covers a page
            // that never reports its load.
            window::first_show_gate(app.handle(), window::FirstShow::SETUP_DONE);
            {
                let handle = app.handle().clone();
                let _ = std::thread::Builder::new()
                    .name("oxitide-first-show".into())
                    .spawn(move || {
                        std::thread::sleep(window::FIRST_SHOW_FALLBACK);
                        window::first_show_gate(&handle, window::FirstShow::PAGE_LOADED);
                    });
            }
            // Background startup: cache cleanup and scheme registration are
            // not needed for the first frame, so they run off the critical
            // path. A quit before this finishes simply skips the scheme
            // restore (no snapshot remembered).
            let bg = app.handle().clone();
            let cache = app.state::<AppState>().cache();
            let trim_covers = local_covers.clone();
            let spawned = std::thread::Builder::new()
                .name("oxitide-startup".into())
                .spawn(move || {
                    // First on this thread: the open is quick, and nothing in the library
                    // can be used until it returns.
                    library::open_at_startup(&bg.state::<AppState>());
                    if let Some(cache) = cache {
                        cache.cleanup();
                        perf::mark("cache_cleanup_done");
                    }
                    // Before the Local library opens below: until then no thumbnail is being written.
                    if let Some(covers) = &trim_covers {
                        covers.trim();
                    }
                    // Previews never claim `tidal://`: two OxiTide builds would
                    // fight over the HKCU handler (V2-D4).
                    if identity::REGISTERS_TIDAL_SCHEME {
                        scheme::remember(scheme::snapshot());
                        #[cfg(any(windows, target_os = "linux"))]
                        if let Err(e) = bg.deep_link().register_all() {
                            tracing::warn!("deep link registration failed: {e}");
                        }
                        scheme::arm_restore();
                    }
                    perf::mark("startup_background_done");
                    // TC-D11: only when `cast.json` exists (one `stat` otherwise, spec §7).
                    cast::app::spawn_startup(&bg);
                    // After the startup marks, so they never wait for `local.db`. Nothing
                    // on the first-frame path waits for it; its scans run on their own thread.
                    sources::local::open_at_startup(&bg);
                    // Last: a set copies the whole library and quick-checks every set.
                    library::daily_at_startup(&bg.state::<AppState>());
                });
            if let Err(e) = spawned {
                tracing::warn!("startup background thread failed: {e}");
            }
            // The playback engine is the app's, not TIDAL's (V2-D2): built once here, on its
            // own thread. The window waits for setup and the page, not for the engine, so the
            // build stays off the path to the first show; `auth_restore` waits for it instead.
            {
                let handle = app.handle().clone();
                let player_thread = std::thread::Builder::new()
                    .name("oxitide-player".into())
                    .spawn(move || {
                        let state = handle.state::<AppState>();
                        let config = state.config();
                        let cache = state
                            .cache()
                            .unwrap_or_else(|| player::build_cache(&config));
                        // A panic must still record an outcome: sign-in and `auth_restore`
                        // wait for one, and would otherwise wait forever.
                        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            commands::build_player(
                                &handle,
                                std::sync::Arc::clone(&state.sources),
                                &config,
                                cache,
                            )
                        }))
                        .unwrap_or_else(|_| {
                            Err("the playback engine panicked while starting".into())
                        });
                        match built {
                            Ok(player) => {
                                state.set_player(player);
                                state.finish_player_build(Ok(()));
                            }
                            Err(error) => {
                                tracing::error!("the playback engine did not start: {error}");
                                state.finish_player_build(Err(error));
                            }
                        }
                    });
                if let Err(e) = player_thread {
                    let error = format!("the playback engine did not start: {e}");
                    tracing::error!("{error}");
                    app.state::<AppState>().finish_player_build(Err(error));
                }
            }
            // Phone remote (Track 11): only when enabled, after the window is
            // shown, off the critical path.
            if app.state::<AppState>().config().remote.enabled {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = remote::host::start(&handle).await;
                });
            }
            updater::spawn_startup_check(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::auth_begin,
            commands::auth_complete,
            commands::auth_take_result,
            commands::auth_restore,
            commands::auth_status,
            commands::auth_logout,
            commands::get_keyring_status,
            commands::get_migration_notice,
            commands::dismiss_migration_notice,
            commands::get_sources,
            commands::get_app_gate,
            commands::auth_deep_link_available,
            commands::finish_onboarding,
            commands::set_source_enabled,
            commands::set_source_order,
            commands::set_default_source,
            commands::local_add_folder,
            commands::local_roots,
            commands::local_remove_root,
            commands::local_rescan,
            commands::local_forget_missing,
            commands::get_notices,
            commands::library_dismiss_warning,
            commands::library_backups,
            commands::library_backup_now,
            commands::library_backup_folder,
            commands::library_backup_delete_plan,
            commands::library_backup_delete,
            commands::library_restore_plan,
            commands::library_restore_parts,
            commands::library_restore,
            commands::earlier_data,
            commands::earlier_data_folder,
            commands::earlier_data_delete,
            commands::local_prefer_folder_art,
            commands::local_fetch_artist_pictures,
            commands::local_fetch_missing_covers,
            commands::local_analysis_status,
            commands::local_analysis,
            commands::local_analysis_pause_while_playing,
            commands::local_analysis_tracks_at_once,
            commands::local_read_beside_playback,
            commands::local_track_file,
            commands::local_show_in_folder,
            commands::local_tags_read,
            commands::local_tags_pick_cover,
            commands::local_tags_write,
            commands::local_tags_restore,
            commands::local_tag_health,
            commands::local_tags_indexed,
            commands::local_tag_health_ignore,
            commands::local_tag_health_unignore,
            commands::local_mixes,
            commands::local_mix,
            commands::local_artist_mix,
            commands::local_similar_mix,
            commands::local_sound_mixes,
            commands::local_mixes_day_start,
            commands::system_clock,
            commands::remove_source,
            commands::oxitide_playlists,
            commands::oxitide_playlist,
            commands::oxitide_playlist_create,
            commands::oxitide_playlist_update,
            commands::oxitide_playlist_delete,
            commands::oxitide_playlists_deleted,
            commands::oxitide_playlist_undelete,
            commands::oxitide_playlist_delete_for_good,
            commands::oxitide_playlist_add,
            commands::oxitide_playlist_remove,
            commands::oxitide_playlist_move,
            commands::oxitide_playlist_export,
            commands::oxitide_playlist_import,
            commands::get_track_summaries,
            commands::search_source,
            commands::search_top,
            commands::set_favorite,
            commands::get_favorite_refs,
            commands::library_albums,
            commands::library_artists,
            commands::library_tracks,
            commands::library_genres,
            commands::library_folder,
            commands::library_album,
            commands::library_artist,
            commands::get_home,
            commands::get_album,
            commands::get_album_tracks,
            commands::get_album_info,
            commands::get_track,
            commands::get_track_credits,
            commands::get_playlist,
            commands::get_playlist_tracks,
            commands::get_artist,
            commands::search,
            commands::search_type,
            commands::get_explore,
            commands::get_page,
            commands::get_feed,
            commands::get_favorite_mixes,
            commands::get_mix,
            commands::get_for_you,
            commands::get_home_extras,
            commands::get_history_mixes,
            commands::get_track_radio,
            commands::get_artist_radio,
            commands::get_similar_artists,
            commands::get_artist_profile,
            commands::get_artist_top_tracks,
            commands::get_artist_top_tracks_page,
            commands::get_artist_albums,
            commands::get_artist_albums_all,
            commands::get_artist_page,
            commands::open_external,
            commands::get_lyrics,
            commands::get_scrobble_status,
            commands::lastfm_begin_auth,
            commands::lastfm_complete_auth,
            commands::lastfm_cancel_auth,
            commands::lastfm_disconnect,
            commands::listenbrainz_connect,
            commands::listenbrainz_disconnect,
            commands::set_scrobble_enabled,
            commands::get_collection_items,
            commands::create_folder,
            commands::rename_folder,
            commands::remove_collection_entry,
            commands::move_playlists_to_folder,
            commands::get_purchases,
            commands::get_favorite_tracks,
            commands::get_favorite_albums,
            commands::get_favorite_artists,
            commands::get_my_profile,
            commands::get_user_public_playlists,
            commands::get_editable_profile,
            commands::update_my_profile,
            commands::upload_my_profile_art,
            commands::remove_my_profile_art,
            commands::get_user_playlists,
            commands::get_favorite_tracks_page,
            commands::get_playlist_tracks_page,
            commands::set_favorite_track,
            commands::set_favorite_album,
            commands::set_favorite_artist,
            commands::get_favorite_ids,
            commands::get_save_for_later_ids,
            commands::get_save_for_later_page,
            commands::set_save_for_later,
            commands::playlist_invite,
            commands::playlist_members,
            commands::create_playlist,
            commands::set_playlist_public,
            commands::rename_playlist,
            commands::delete_playlist,
            commands::add_playlist_tracks,
            commands::remove_playlist_items,
            commands::restore_playlist_items,
            commands::move_playlist_items,
            commands::retry,
            commands::play_tracks,
            commands::queue_extend_context,
            commands::play_track_ids,
            commands::play_page_items,
            commands::play_pause,
            commands::next,
            commands::prev,
            commands::seek,
            commands::set_volume,
            commands::fade_and_pause,
            commands::get_history_page,
            commands::get_stats,
            commands::get_artist_top_plays,
            commands::clear_history,
            commands::set_history_enabled,
            commands::set_history_max_entries,
            commands::get_track_flags,
            commands::get_play_counts,
            commands::get_album_release_dates,
            commands::set_block_explicit,
            commands::set_autoplay,
            commands::set_block_ai,
            commands::set_show_labels,
            commands::set_shuffle,
            commands::set_repeat,
            commands::queue_reorder,
            commands::queue_remove,
            commands::queue_add,
            commands::queue_play_next,
            commands::queue_insert,
            commands::queue_clear,
            commands::apply_content_filters,
            commands::get_playback_state,
            commands::get_restored_session,
            commands::restore_session,
            commands::set_play_source,
            commands::clear_session,
            commands::get_config,
            commands::get_output_devices,
            commands::set_output_device,
            commands::set_device_mode,
            commands::set_device_prefs,
            commands::set_device_icons,
            commands::move_device_prefs,
            commands::set_preferred_quality,
            commands::set_exclusive_fallback,
            commands::set_exclusive_volume_warning,
            commands::set_dsp_settings,
            commands::automix_render,
            commands::get_audio_status,
            commands::get_cache_status,
            commands::clear_cache,
            commands::set_allow_fallback,
            commands::set_quality_display,
            commands::set_search_scope,
            commands::set_shortcut,
            commands::reset_shortcuts,
            commands::tidal_known_formats,
            commands::set_ui_mode,
            commands::set_theme,
            commands::set_instrument_tone,
            commands::set_typeface,
            commands::set_custom_typeface,
            commands::set_density,
            commands::set_cover_shape,
            commands::set_dynamic_color,
            commands::set_accent,
            commands::set_accent_custom,
            commands::accent_palette,
            commands::get_system_accent,
            commands::get_desktop_colors,
            commands::set_color_source,
            commands::set_rack_settings,
            commands::set_glass_settings,
            commands::get_window_material,
            commands::get_wallpaper,
            commands::pick_wallpaper,
            commands::clear_wallpaper,
            commands::set_level_meter,
            commands::set_queue_width,
            commands::set_mini_mode,
            commands::set_start_in_mini,
            commands::set_oneko,
            commands::set_catjam,
            commands::set_catjam_coat,
            commands::set_language,
            commands::set_zoom,
            commands::set_shell_language,
            commands::set_catjam_scale,
            commands::set_beat_tracking,
            commands::set_position_feed_live,
            commands::set_hover_panels,
            commands::set_row_separators,
            commands::set_sidebar_record_size,
            commands::set_sidebar_record_fade,
            commands::set_grain,
            commands::set_panel_glass,
            commands::set_player_bar_style,
            commands::set_queue_style,
            commands::set_smtc,
            commands::set_discord,
            commands::set_close_to_tray,
            commands::get_update_support,
            commands::check_for_update,
            commands::download_update,
            commands::cancel_update_download,
            commands::install_update,
            commands::get_update_status,
            commands::skip_update,
            commands::get_whats_new,
            commands::mark_notes_seen,
            commands::take_update_resume,
            commands::set_update_check_on_start,
            commands::set_hotkey,
            commands::set_hotkey_capture,
            commands::get_hotkey_status,
            commands::set_up_portal_hotkeys,
            commands::change_portal_hotkeys,
            commands::set_cache_max_size_mb,
            commands::set_cache_clear_on_exit,
            commands::set_cache_dir,
            commands::get_config_problem,
            commands::open_config_folder,
            commands::pick_cache_dir,
            commands::get_custom_titlebar,
            commands::set_snap_target,
            commands::get_logs_dir,
            commands::open_logs_folder,
            commands::log_page_error,
            commands::field_log_status,
            commands::field_ui_events,
            commands::field_marker_begin,
            commands::field_marker_note,
            commands::get_diagnostics,
            commands::perf_mark,
            commands::perf_quit,
            commands::perf_close_window,
            commands::perf_add_library,
            commands::get_perf_snapshot,
            commands::perf_submit_ui_metrics,
            commands::perf_queue_build,
            commands::perf_cast_status,
            commands::analyze_cover,
            commands::get_remote_status,
            commands::set_remote_enabled,
            commands::set_remote_settings,
            commands::begin_remote_pairing,
            commands::cancel_remote_pairing,
            commands::list_remote_devices,
            commands::rename_remote_device,
            commands::revoke_remote_device,
            commands::resolve_remote_pair_request,
            commands::get_connect_settings,
            commands::set_connect_settings,
            commands::get_known_cast_devices,
            commands::forget_cast_device,
            commands::get_cast_report,
            commands::get_cast_devices,
            commands::stop_cast_discovery,
            commands::cast_to,
            commands::stop_cast,
            commands::get_cast_status,
            commands::cast_reattach,
            commands::answer_cast_quit,
        ])
        .build(context)
        .unwrap_or_else(|e| panic!("error while building {}: {e}", identity::PRODUCT_NAME))
        .run(|app_handle, event| match event {
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { api, .. },
                ..
            } if label == "main" => {
                save_window_state(app_handle);
                if app_handle.state::<AppState>().config().ui.close_to_tray {
                    api.prevent_close();
                    window::hide_main(app_handle);
                } else if !cast::app::may_quit(app_handle) {
                    // Casting (TC-D3): the quit dialog, or the device's stop first.
                    api.prevent_close();
                }
            }
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Resized(size),
                ..
            } if label == "main" => window::note_resized(app_handle, size),
            tauri::RunEvent::Exit => run_exit_work(app_handle),
            _ => {}
        });
}

/// Shutdown persistence. Runs on `RunEvent::Exit`, and before a Windows update
/// install, whose installer ends the process without that event.
fn run_exit_work(app_handle: &tauri::AppHandle) {
    scheme::restore_remembered();
    remote::host::stop_now(app_handle);
    let state = app_handle.state::<AppState>();
    // TC-D10: a cast still running here met an exit that cannot ask (the updater's
    // install, an OS shutdown or log-off, any exit past the quit's own stop): it stops
    // within 300 ms, before the engine is shut down. Queues left go to `cast.json`.
    cast::app::stop_for_exit(&state);
    // A restore has replaced these files and the app restarts from them: the flushes
    // would write the live state over the restored copies.
    if !state.restoring() {
        if let Some(saver) = state.session_saver() {
            saver.flush_now();
        }
        if let Some(history) = state.history() {
            history.finalize_now();
        }
    }
    // After the flushes. The engine's listeners are cleared as it stops, so nothing it
    // emits later reaches the saver or the history; the stop is awaited for at most a
    // second. Media and Discord are not dropped here: their drop joins a thread that
    // may sit in a blocking call, and the process ends them.
    state.shut_down_player();
    let config = state.config();
    if config.cache.clear_on_exit {
        if let Some(cache) = state.cache() {
            cache.clear();
        }
    }
    // Last: a scan stops within a second, and the flushes above must not wait for it.
    if let Some(local) = state.sources.local() {
        local.shutdown();
    }
    // After everything else, so its warnings are in the field log too.
    field_log::finish();
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::SubscriberExt;

    /// Records `<target> <level>` for every event that reaches it.
    struct Seen(Arc<Mutex<Vec<String>>>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Seen {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let meta = event.metadata();
            self.0
                .lock()
                .unwrap()
                .push(format!("{} {}", meta.target(), meta.level()));
        }
    }

    /// T56: `RUST_LOG=trace` must not let tungstenite's frame logging (the token, the
    /// device's address) through; everything else follows the filter as before.
    #[test]
    fn rust_log_trace_still_drops_the_frame_loggers_debug_and_trace() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new(
                "trace,tungstenite=trace,tokio_tungstenite::compat=trace",
            ))
            .with(super::frame_logger_pin())
            .with(Seen(seen.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::trace!(target: "tungstenite::protocol", "frame");
            tracing::debug!(target: "tungstenite", "frame");
            tracing::trace!(target: "tokio_tungstenite::compat", "frame");
            tracing::debug!(target: "tokio_tungstenite", "frame");
            tracing::info!(target: "tungstenite::handshake", "kept");
            tracing::warn!(target: "tokio_tungstenite", "kept");
            tracing::trace!(target: "oxitide_app::cast", "kept");
            tracing::debug!(target: "tungstenite_other", "kept");
        });
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![
                "tungstenite::handshake INFO",
                "tokio_tungstenite WARN",
                "oxitide_app::cast TRACE",
                "tungstenite_other DEBUG",
            ]
        );
    }

    #[test]
    fn the_default_filter_keeps_its_info_level_with_the_pin() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("info"))
            .with(super::frame_logger_pin())
            .with(Seen(seen.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!(target: "oxitide_app", "dropped");
            tracing::info!(target: "oxitide_app", "kept");
            tracing::info!(target: "tungstenite", "kept");
        });
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec!["oxitide_app INFO", "tungstenite INFO"]
        );
    }
}
