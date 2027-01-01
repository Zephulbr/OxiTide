use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use oxitide_audio::cache::DiskCache;
use oxitide_audio::engine::Engine;
use oxitide_core::{SourceInfo, SourceState};
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::pkce::Pkce;
use oxitide_tidal::shares::PlaylistInvite;
use oxitide_tidal::token_store::{KeyringStatus, TokenStore};
use oxitide_tidal::Error;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::artwork::ArtworkService;
use crate::commands::LoginOutcome;
use crate::config::Config;
use crate::library::LibraryStatus;
use crate::lyrics::LyricsService;
use crate::scrobble::ScrobblerService;
use crate::window::FullGeometry;

pub struct Player {
    pub engine: Engine,
}

/// A login that has started and is waiting for the browser redirect.
pub struct PendingLogin {
    pub pkce: Pkce,
    pub state: String,
    pub redirect_uri: String,
}

#[derive(Default)]
pub struct AppState {
    pub pending_login: Mutex<Option<PendingLogin>>,
    pub last_login: Mutex<Option<LoginOutcome>>,
    pub client: RwLock<Option<TidalClient>>,
    /// The app's engine (V2-D2): built once at startup, and never replaced by a
    /// sign-in, sign-out or expiry.
    pub player: RwLock<Option<Arc<Player>>>,
    /// Every source of this build, in `[sources]` order (V2-D2 / V2-D24).
    /// Created with the state and alive for the whole process.
    pub sources: Arc<crate::sources::SourceRegistry>,
    pub config: Mutex<Config>,
    /// The full-window geometry stashed while the mini player is active.
    pub pre_mini: Mutex<Option<FullGeometry>>,
    /// Linux: the last size (stored units) the compositor gave the full,
    /// unmaximized window. GTK can report a stale size after a hide, so this
    /// is what a show from the tray re-applies and what close saves.
    pub last_size: Mutex<Option<(u32, u32)>>,
    pub cache: Mutex<Option<Arc<DiskCache>>>,
    /// The `cache.dir` the open cache was built from ("" = default). A saved
    /// change takes effect at the next start; this tells the UI it is pending.
    pub cache_dir_at_start: Mutex<String>,
    pub artwork: Mutex<Option<Arc<ArtworkService>>>,
    pub lyrics: Mutex<Option<Arc<LyricsService>>>,
    pub scrobbler: Mutex<Option<Arc<ScrobblerService>>>,
    /// Persists the playback session across restarts; `None` when the app has
    /// no writable data directory.
    pub session_saver: Mutex<Option<Arc<crate::session::SessionSaver>>>,
    /// Local playback history; `None` when the app has no writable data
    /// directory.
    pub history: Mutex<Option<Arc<crate::history::HistoryStore>>>,
    /// Content-blocking flag cache; `None` only before startup wiring.
    pub track_flags: Mutex<Option<Arc<crate::track_flags::TrackFlagsStore>>>,
    /// `library.db` (V2-D23), opened on the startup background thread. Not ready
    /// until that thread has tried; a file that cannot be opened is `Failed`, and
    /// nothing is written to it.
    pub library: Mutex<LibraryStatus>,
    /// The background check of the playing queue against the content filters.
    filter_sweep: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// System tray handle; `None` when the tray could not be created.
    pub tray: Mutex<Option<tauri::tray::TrayIcon>>,
    /// The tray menu's items, relabelled when the shell language changes.
    pub tray_items: Mutex<crate::tray::TrayItems>,
    /// The process-wide token store chosen at startup (keyring or session-only).
    pub token_store: RwLock<Option<Arc<dyn TokenStore>>>,
    /// Result of the startup keyring probe, exposed to the UI.
    pub keyring_status: Mutex<Option<KeyringStatus>>,
    /// Why `config.toml` could not be read at startup (defaults in use).
    pub config_problem: Mutex<Option<crate::config::ConfigProblem>>,
    pub media: Mutex<Option<crate::media_controls::MediaSession>>,
    pub discord: Mutex<Option<crate::discord::DiscordPresence>>,
    /// Hi-Fi Rack level meter emitter; idle unless the UI enables it.
    pub meter: crate::meter::MeterEmitter,
    /// CatJam is mounted and the window visible: the engine analyzes beats
    /// (applied to every player).
    beat_tracking: AtomicBool,
    /// The phone remote server; `None` while disabled (Track 11).
    pub remote: Mutex<Option<Arc<crate::remote::RemoteService>>>,
    /// Why an enabled remote is not listening (bind failure).
    pub remote_error: Mutex<Option<String>>,
    /// Serializes remote start/stop.
    pub remote_lifecycle: tokio::sync::Mutex<()>,
    /// Paired phones (`remote.json`), loaded on first use.
    pub remote_devices: std::sync::OnceLock<Arc<crate::remote::pairing::DeviceStore>>,
    /// The release `check_for_update` found and its download (`updater.rs`).
    pub update: Mutex<crate::updater::PendingUpdate>,
    /// What's new on this start, decided before anything wrote the config
    /// (`update_state::startup`); cleared once the notes have shown.
    pub whats_new: Mutex<Option<crate::update_state::WhatsNew>>,
    /// Album release dates for track sorting, opened on first use.
    album_dates: std::sync::OnceLock<Arc<crate::album_dates::AlbumDatesStore>>,
    /// Collaborator invitations made this session (cleared on sign-out).
    pub invites: InviteCache,
    /// Keeps the queue going with similar tracks (`[playback] autoplay`).
    pub autoplay: crate::autoplay::Autoplay,
    /// What each output device can play (the picker's "Up to …" line).
    pub device_caps: crate::device_caps::DeviceCapsStore,
    /// The real formats of TIDAL tracks played here (UP-D4), for detailed
    /// quality in track lists.
    pub tidal_formats: crate::tidal_formats::TidalFormats,
    /// The devices the picker last listed, for remembering a selected or
    /// pinned device's name while it is unplugged.
    pub last_devices: Mutex<Vec<oxitide_audio::output::OutputDevice>>,
    /// TIDAL Connect (M6b): known devices, `cast.json`, the cast log and the device
    /// browse. Nothing in it runs until it is used.
    pub cast: crate::cast::Cast,
    /// A library restore is replacing the state files and the app is about to
    /// restart: the exit flushes must not write over the restored copies.
    restoring: AtomicBool,
    /// The user dismissed the `library.db` notice in this session.
    library_notice_dismissed: AtomicBool,
    /// The startup build of the player (`commands::build_player`), set once when
    /// it has finished: `Ok` once the engine is in the slot, else why it failed.
    player_build: std::sync::OnceLock<Result<(), String>>,
    /// Wakes `wait_for_player` when `player_build` is set.
    player_built: tokio::sync::Notify,
    session_expired: AtomicBool,
    handle: Mutex<Option<AppHandle>>,
}

impl AppState {
    pub fn set_pending(&self, pending: PendingLogin) {
        *self.pending_login.lock().unwrap() = Some(pending);
    }

    pub fn take_pending(&self) -> Option<PendingLogin> {
        self.pending_login.lock().unwrap().take()
    }

    pub fn set_last_login(&self, outcome: LoginOutcome) {
        *self.last_login.lock().unwrap() = Some(outcome);
    }

    pub fn clear_last_login(&self) {
        *self.last_login.lock().unwrap() = None;
    }

    pub fn take_last_login(&self) -> Option<LoginOutcome> {
        self.last_login.lock().unwrap().take()
    }

    pub fn is_logged_in(&self) -> bool {
        self.client.read().unwrap().is_some()
    }

    /// A fresh TIDAL client: remember it and tell the source, which builds TIDAL's
    /// resolver here. A resolver failure is a login failure. The engine is not
    /// touched: it is the app's, built at startup (V2-D2).
    pub fn set_client(&self, client: TidalClient) -> Result<(), String> {
        let changed = self.sources.tidal_signed_in(client.clone())?;
        *self.client.write().unwrap() = Some(client);
        if let Some(info) = changed {
            self.sources_changed([info]);
        }
        // Local artist pictures come from TIDAL (V2-D44): a sign-in may let them through.
        if let Some(local) = self.sources.local() {
            local.wake_fetcher();
        }
        Ok(())
    }

    pub fn set_player(&self, player: Player) {
        player
            .engine
            .set_beat_tracking(self.beat_tracking.load(Ordering::SeqCst));
        let old = self.player.write().unwrap().replace(Arc::new(player));
        // Dropped after the lock is released: tearing down the old engine must
        // never run under (or poison) the player lock.
        drop(old);
    }

    /// Turn beat analysis on or off now and for any player built later.
    pub fn set_beat_tracking(&self, enabled: bool) {
        self.beat_tracking.store(enabled, Ordering::SeqCst);
        if let Some(player) = self.player() {
            player.engine.set_beat_tracking(enabled);
        }
    }

    pub fn player(&self) -> Option<Arc<Player>> {
        self.player.read().unwrap().clone()
    }

    /// Records the outcome of the startup build (`commands::build_player`). The
    /// engine is in the slot before `Ok` is recorded.
    pub fn finish_player_build(&self, outcome: Result<(), String>) {
        let _ = self.player_build.set(outcome);
        self.player_built.notify_waiters();
    }

    /// Waits until the startup build has finished, and fails with its error if it
    /// did not succeed. Sign-in and `auth_restore` wait here before they answer,
    /// so the UI never reaches the engine before it exists.
    pub async fn wait_for_player(&self) -> Result<(), String> {
        loop {
            // Created before the check, so a build that finishes in between wakes it.
            let built = self.player_built.notified();
            if let Some(outcome) = self.player_build.get() {
                return outcome.clone();
            }
            built.await;
        }
    }

    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    /// "Show Connect devices", without copying the whole config (the phone's state
    /// events read it).
    pub fn show_connect_devices(&self) -> bool {
        self.config.lock().unwrap().connect.show_devices
    }

    /// Store `config` and let the registry follow its `[sources]` section.
    /// Returns the source infos the section change has to announce (empty when
    /// nothing moved), so a command that writes the section can emit them.
    pub fn set_config(&self, config: Config) -> Vec<crate::sources::SourceInfo> {
        let changed = self.sources.set_section(&config.sources);
        *self.config.lock().unwrap() = config;
        changed
    }

    pub fn pre_mini(&self) -> Option<FullGeometry> {
        *self.pre_mini.lock().unwrap()
    }

    pub fn set_pre_mini(&self, geometry: FullGeometry) {
        *self.pre_mini.lock().unwrap() = Some(geometry);
    }

    pub fn last_size(&self) -> Option<(u32, u32)> {
        *self.last_size.lock().unwrap()
    }

    pub fn set_last_size(&self, size: (u32, u32)) {
        *self.last_size.lock().unwrap() = Some(size);
    }

    pub fn take_pre_mini(&self) -> Option<FullGeometry> {
        self.pre_mini.lock().unwrap().take()
    }

    pub fn set_cache(&self, cache: Arc<DiskCache>) {
        *self.cache.lock().unwrap() = Some(cache);
    }

    pub fn cache(&self) -> Option<Arc<DiskCache>> {
        self.cache.lock().unwrap().clone()
    }

    pub fn set_cache_dir_at_start(&self, dir: String) {
        *self.cache_dir_at_start.lock().unwrap() = dir;
    }

    pub fn cache_dir_at_start(&self) -> String {
        self.cache_dir_at_start.lock().unwrap().clone()
    }

    pub fn set_artwork(&self, artwork: ArtworkService) {
        *self.artwork.lock().unwrap() = Some(Arc::new(artwork));
    }

    pub fn artwork(&self) -> Option<Arc<ArtworkService>> {
        self.artwork.lock().unwrap().clone()
    }

    pub fn set_lyrics(&self, service: LyricsService) {
        *self.lyrics.lock().unwrap() = Some(Arc::new(service));
    }

    pub fn lyrics(&self) -> Option<Arc<LyricsService>> {
        self.lyrics.lock().unwrap().clone()
    }

    pub fn set_scrobbler(&self, service: Arc<ScrobblerService>) {
        *self.scrobbler.lock().unwrap() = Some(service);
    }

    pub fn scrobbler(&self) -> Option<Arc<ScrobblerService>> {
        self.scrobbler.lock().unwrap().clone()
    }

    pub fn set_session_saver(&self, saver: Arc<crate::session::SessionSaver>) {
        *self.session_saver.lock().unwrap() = Some(saver);
    }

    pub fn session_saver(&self) -> Option<Arc<crate::session::SessionSaver>> {
        self.session_saver.lock().unwrap().clone()
    }

    pub fn set_history(&self, store: Arc<crate::history::HistoryStore>) {
        *self.history.lock().unwrap() = Some(store);
    }

    pub fn history(&self) -> Option<Arc<crate::history::HistoryStore>> {
        self.history.lock().unwrap().clone()
    }

    pub fn set_track_flags(&self, store: Arc<crate::track_flags::TrackFlagsStore>) {
        *self.track_flags.lock().unwrap() = Some(store);
    }

    pub fn track_flags(&self) -> Option<Arc<crate::track_flags::TrackFlagsStore>> {
        self.track_flags.lock().unwrap().clone()
    }

    pub fn set_library(&self, status: LibraryStatus) {
        *self.library.lock().unwrap() = status;
    }

    /// The open library, or the reason it is not available. Callers get the error
    /// at once; nothing waits for the startup thread.
    pub fn library(&self) -> Result<Arc<crate::library::Library>, String> {
        match &*self.library.lock().unwrap() {
            LibraryStatus::Open(library) => Ok(library.clone()),
            LibraryStatus::NotReady => Err("the library is not ready".to_owned()),
            LibraryStatus::Failed(reason) => Err(reason.clone()),
        }
    }

    /// Takes the open library out for a restore (V2-D31). The status is `NotReady`
    /// until the caller sets it again. `None` when no library is open; a failed open
    /// stays failed. Refused while the startup open is still running.
    pub fn take_library(&self) -> Result<Option<Arc<crate::library::Library>>, String> {
        let mut status = self
            .library
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match std::mem::take(&mut *status) {
            LibraryStatus::Open(library) => Ok(Some(library)),
            LibraryStatus::NotReady => Err("the library is still opening".to_owned()),
            failed @ LibraryStatus::Failed(_) => {
                *status = failed;
                Ok(None)
            }
        }
    }

    /// A restore is replacing the state files (see `restoring`). The session saver stops
    /// writing at once: it saves on its own while music plays, not only at exit.
    pub fn set_restoring(&self, restoring: bool) {
        self.restoring.store(restoring, Ordering::SeqCst);
        if let Some(saver) = self.session_saver() {
            saver.hold(restoring);
        }
    }

    pub fn restoring(&self) -> bool {
        self.restoring.load(Ordering::SeqCst)
    }

    /// The user dismissed the `library.db` notice; it stays hidden until the next start.
    pub fn dismiss_library_notice(&self) {
        self.library_notice_dismissed.store(true, Ordering::SeqCst);
    }

    pub fn library_notice_dismissed(&self) -> bool {
        self.library_notice_dismissed.load(Ordering::SeqCst)
    }

    /// Replace the queue check (`None` only stops it): one at a time, for the
    /// newest play.
    pub fn set_filter_sweep(&self, sweep: Option<tauri::async_runtime::JoinHandle<()>>) {
        let old = std::mem::replace(&mut *self.filter_sweep.lock().unwrap(), sweep);
        if let Some(old) = old {
            old.abort();
        }
    }

    pub fn album_dates(&self) -> Arc<crate::album_dates::AlbumDatesStore> {
        self.album_dates
            .get_or_init(|| {
                Arc::new(crate::album_dates::AlbumDatesStore::start(
                    crate::album_dates::album_dates_path(),
                ))
            })
            .clone()
    }

    pub fn set_tray(&self, tray: tauri::tray::TrayIcon, items: crate::tray::TrayItems) {
        *self.tray.lock().unwrap() = Some(tray);
        *self.tray_items.lock().unwrap() = items;
    }

    /// Relabel the tray menu in the current shell language.
    pub fn relabel_tray(&self) {
        crate::tray::relabel(&self.tray_items.lock().unwrap());
    }

    pub fn tray(&self) -> Option<tauri::tray::TrayIcon> {
        self.tray.lock().unwrap().clone()
    }

    pub fn set_token_store(&self, store: Arc<dyn TokenStore>) {
        *self.token_store.write().unwrap() = Some(store);
    }

    pub fn token_store(&self) -> Option<Arc<dyn TokenStore>> {
        self.token_store.read().unwrap().clone()
    }

    pub fn set_keyring_status(&self, status: KeyringStatus) {
        *self.keyring_status.lock().unwrap() = Some(status);
    }

    /// The startup probe result; persistence is assumed until main sets it.
    pub fn keyring_status(&self) -> KeyringStatus {
        self.keyring_status
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(KeyringStatus::persistent)
    }

    pub fn set_config_problem(&self, problem: Option<crate::config::ConfigProblem>) {
        *self.config_problem.lock().unwrap() = problem;
    }

    pub fn config_problem(&self) -> Option<crate::config::ConfigProblem> {
        self.config_problem.lock().unwrap().clone()
    }

    /// The media session belongs to the engine it was built with: it is held for
    /// the process, so a sign-in or sign-out never ends it.
    pub fn set_media(&self, session: crate::media_controls::MediaSession) {
        *self.media.lock().unwrap() = Some(session);
    }

    /// Held for the process with the engine, like the media session.
    pub fn set_discord(&self, service: crate::discord::DiscordPresence) {
        *self.discord.lock().unwrap() = Some(service);
    }

    pub fn remote(&self) -> Option<Arc<crate::remote::RemoteService>> {
        self.remote.lock().unwrap().clone()
    }

    /// Remember the app handle so `notify_session_expired` can reach the UI.
    pub fn set_handle(&self, handle: AppHandle) {
        *self.handle.lock().unwrap() = Some(handle);
    }

    #[allow(dead_code)]
    pub fn session_expired(&self) -> bool {
        self.session_expired.load(Ordering::SeqCst)
    }

    /// What the window should show at start (V2-D2, V2-D36, V2-D37). Answers
    /// from TIDAL's state as it is now, so the UI asks after `auth_restore`.
    pub fn app_gate(&self) -> AppGate {
        gate_for(&self.sources.infos(), self.config().ui.onboarded)
    }

    /// Exit: the engine stops and is released. The slot is cleared under the lock,
    /// and the engine is shut down and dropped after it is released (AGENTS.md's
    /// teardown rule). Nothing else replaces or clears the engine.
    ///
    /// The shutdown runs on a helper thread, and exit waits at most
    /// `PLAYER_STOP_WAIT` for it. The engine holds its listeners lock while a
    /// subscriber runs, and a subscriber can wait for the main thread (a tray
    /// tooltip update does), so exit must not take that lock on the main thread.
    pub fn shut_down_player(&self) {
        let old = self.player.write().unwrap().take();
        let Some(player) = old else {
            return;
        };
        let (done, stopped) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("oxitide-player-stop".into())
            .spawn(move || {
                player.engine.shutdown();
                drop(player);
                let _ = done.send(());
            });
        if spawned.is_ok() {
            let _ = stopped.recv_timeout(PLAYER_STOP_WAIT);
        }
    }

    /// The `session_expired` payload for the current sources.
    pub fn session_expired_payload(&self) -> SessionExpired {
        SessionExpired {
            tidal_only: only_tidal_enabled(&self.sources.infos()),
        }
    }

    /// Flag the session as expired and tell the UI: `session_expired`, with
    /// whether TIDAL is the only enabled source (the full-screen login, else the
    /// inline notice). Idempotent: the first signal wins. TIDAL's source hears
    /// about it every time (the source itself deduplicates its reported state).
    pub fn notify_session_expired(&self) {
        let changed = self.sources.tidal_session_expired();
        if !self.session_expired.swap(true, Ordering::SeqCst) {
            tracing::warn!("TIDAL session expired; waiting for a new login");
            let payload = self.session_expired_payload();
            if let Some(handle) = self.handle.lock().unwrap().as_ref() {
                let _ = handle.emit("session_expired", payload);
            }
            crate::remote::host::session_changed(self, crate::remote::events::SessionKind::Expired);
        }
        if let Some(info) = changed {
            self.sources_changed([info]);
        }
    }

    /// Announce changed sources on `source_changed`, one event per info.
    ///
    /// The only place the event leaves the app: Tauri's emitter here, a
    /// recorder in `sources::emit_source_changed`'s tests.
    pub fn sources_changed(&self, infos: impl IntoIterator<Item = crate::sources::SourceInfo>) {
        let handle = self.handle.lock().unwrap().clone();
        crate::sources::emit_source_changed(infos, |info| {
            if let Some(handle) = &handle {
                let _ = handle.emit(crate::sources::SOURCE_CHANGED_EVENT, info);
            }
        });
    }

    /// A favorite changed on any surface: tell the desktop UI (`favorite_changed`)
    /// and connected phones, so a heart toggled on one shows on the other.
    pub fn favorite_changed(&self, change: crate::remote::events::FavoriteChange) {
        if let Some(handle) = self.handle.lock().unwrap().as_ref() {
            let _ = handle.emit(crate::remote::host::FAVORITE_CHANGED_EVENT, change.clone());
        }
        if let Some(remote) = self.remote() {
            remote.favorite_changed(change);
        }
    }

    /// An OxiTide playlist changed (`oxitide_playlists_changed`, the desktop UI only):
    /// its ref, or `None` when a change touched many of them (V2-D21).
    pub fn playlists_changed(&self, id: Option<&oxitide_core::PlaylistRef>) {
        let handle = self.handle.lock().unwrap().clone();
        if let Some(handle) = handle {
            let _ = handle.emit(crate::library::playlists::PLAYLISTS_CHANGED_EVENT, id);
        }
    }

    pub fn clear_session_expired(&self) {
        self.session_expired.store(false, Ordering::SeqCst);
        // A new login replaced the session; an expiry the old player saw no
        // longer applies to the source either.
        self.sources.tidal_session_restored();
    }

    /// Map a TIDAL client error to a command error string, signalling the UI
    /// when the session is no longer valid.
    pub fn fail_tidal(&self, error: Error) -> String {
        if matches!(error, Error::Unauthorized) {
            self.notify_session_expired();
        }
        error.to_string()
    }

    /// `fail_tidal` for the source-neutral commands: a source's failure as a
    /// command error string. TIDAL's `Auth` while a login exists is a session
    /// the client could not refresh, so it takes the same expiry path. A
    /// signed-out TIDAL also answers `Auth`, but without a login there is
    /// nothing to expire, and a sign-out must not read as an expiry.
    pub fn source_failed(&self, source: &str, error: oxitide_core::SourceError) -> String {
        if source == crate::sources::TIDAL_KEY
            && matches!(error, oxitide_core::SourceError::Auth(_))
            && self.is_logged_in()
        {
            self.notify_session_expired();
        }
        error.to_string()
    }

    /// The engine stopped on an `auth` error: a TIDAL track it could not resolve.
    /// That is an expiry only while a session exists. A signed-out TIDAL has
    /// nothing to expire (see `source_failed`), so the error reaches the UI as the
    /// queue's stop and nothing more.
    pub fn engine_auth_failed(&self) {
        if self.is_logged_in() {
            self.notify_session_expired();
        }
    }

    /// TIDAL signed out: its client and resolver go, and the expiry flag clears.
    /// The engine, its queue, the media sessions and the other sources stay. What
    /// happens to the queue is decided by `commands::auth_logout`.
    pub fn logout(&self) {
        // The check asks TIDAL with the login that ends here.
        self.set_filter_sweep(None);
        *self.client.write().unwrap() = None;
        let changed = self.sources.tidal_signed_out();
        self.invites.clear();
        self.clear_session_expired();
        if let Some(info) = changed {
            self.sources_changed([info]);
        }
    }
}

/// How long exit waits for the engine to stop; the scan host waits the same.
const PLAYER_STOP_WAIT: Duration = Duration::from_secs(1);

/// The sources the registry has enabled: every one whose state is not `disabled`.
fn enabled_infos(infos: &[SourceInfo]) -> Vec<&SourceInfo> {
    infos
        .iter()
        .filter(|info| info.state != SourceState::Disabled)
        .collect()
}

/// Whether TIDAL is the only enabled source (V2-D36). It decides what a TIDAL
/// sign-out does to the queue, and whether an expiry is the full-screen login.
pub fn only_tidal_enabled(infos: &[SourceInfo]) -> bool {
    matches!(enabled_infos(infos).as_slice(), [only] if only.key.as_str() == crate::sources::TIDAL_KEY)
}

/// What the window shows at start (V2-D2, V2-D36, V2-D37).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppGate {
    /// Choose the sources and set them up (V2-D37).
    Onboarding,
    /// The full-screen TIDAL login: TIDAL is the only enabled source, signed out.
    TidalLogin,
    /// The app. A source that is not ready says so in its own area.
    App,
}

/// The start gate as a pure function of the registry's infos and the durable
/// onboarding marker (`[ui] onboarded`, V2-D37). Onboarding when nothing is enabled,
/// or while onboarding is not finished and every enabled source is still unset
/// (`needs_setup` or `signed_out`). The full-screen TIDAL login when TIDAL is the
/// only enabled source and it is signed out. The app otherwise.
pub fn gate_for(infos: &[SourceInfo], onboarded: bool) -> AppGate {
    let enabled = enabled_infos(infos);
    if enabled.is_empty() {
        return AppGate::Onboarding;
    }
    let unset =
        |info: &&SourceInfo| matches!(info.state, SourceState::NeedsSetup | SourceState::SignedOut);
    if !onboarded && enabled.iter().all(unset) {
        return AppGate::Onboarding;
    }
    match enabled.as_slice() {
        [only]
            if only.key.as_str() == crate::sources::TIDAL_KEY
                && only.state == SourceState::SignedOut =>
        {
            AppGate::TidalLogin
        }
        _ => AppGate::App,
    }
}

/// The `session_expired` payload (V2-D36). `tidal_only`: TIDAL is the only enabled
/// source, so the expiry is the full-screen login; with another source enabled it
/// is an inline notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SessionExpired {
    pub tidal_only: bool,
}

/// Collaborator invitations created this session, one per playlist (spec
/// CO-D3). Links are reusable, so a copy reuses the last one until it is near
/// its seven-day expiry instead of leaving a trail of live invites. Nothing is
/// persisted.
#[derive(Default)]
pub struct InviteCache {
    entries: Mutex<HashMap<String, (PlaylistInvite, Instant)>>,
}

impl InviteCache {
    /// TIDAL expires new shares seven days after creation.
    const LIFETIME: Duration = Duration::from_secs(7 * 24 * 3600);
    /// A link this close to expiry is replaced rather than handed out.
    const MARGIN: Duration = Duration::from_secs(3600);

    pub fn get(&self, uuid: &str) -> Option<PlaylistInvite> {
        self.get_at(uuid, Instant::now())
    }

    fn get_at(&self, uuid: &str, now: Instant) -> Option<PlaylistInvite> {
        let entries = self.entries.lock().unwrap();
        let (invite, created) = entries.get(uuid)?;
        (now.saturating_duration_since(*created) + Self::MARGIN < Self::LIFETIME)
            .then(|| invite.clone())
    }

    pub fn insert(&self, uuid: &str, invite: PlaylistInvite) {
        self.insert_at(uuid, invite, Instant::now());
    }

    fn insert_at(&self, uuid: &str, invite: PlaylistInvite, created: Instant) {
        self.entries
            .lock()
            .unwrap()
            .insert(uuid.to_string(), (invite, created));
    }

    pub fn take(&self, uuid: &str) -> Option<PlaylistInvite> {
        self.entries
            .lock()
            .unwrap()
            .remove(uuid)
            .map(|(invite, _)| invite)
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_login_is_taken_once() {
        let state = AppState::default();
        state.set_pending(PendingLogin {
            pkce: Pkce::from_parts("v".into(), "k".into()),
            state: "s".into(),
            redirect_uri: "tidal://login/auth".into(),
        });
        assert!(state.take_pending().is_some());
        assert!(state.take_pending().is_none());
    }

    fn invite(code: &str) -> PlaylistInvite {
        PlaylistInvite {
            share_id: format!("s-{code}"),
            code: code.into(),
            expires_at: None,
            url: format!("https://tidal.com/playlist/p/invite?code={code}"),
        }
    }

    #[test]
    fn invites_are_reused_until_an_hour_before_expiry() {
        let cache = InviteCache::default();
        let created = Instant::now();
        cache.insert_at("p", invite("a"), created);
        let day = Duration::from_secs(24 * 3600);
        assert_eq!(cache.get_at("p", created).map(|i| i.code), Some("a".into()));
        assert!(cache.get_at("p", created + 6 * day).is_some());
        assert!(
            cache
                .get_at("p", created + 7 * day - Duration::from_secs(1800))
                .is_none(),
            "a link in its last hour is replaced"
        );
        assert!(cache.get_at("other", created).is_none());
    }

    #[test]
    fn invites_are_dropped_on_take_and_sign_out() {
        let state = AppState::default();
        state.invites.insert("p", invite("a"));
        assert_eq!(state.invites.take("p").map(|i| i.code), Some("a".into()));
        assert!(state.invites.get("p").is_none());
        state.invites.insert("q", invite("b"));
        state.logout();
        assert!(state.invites.get("q").is_none());
    }

    #[test]
    fn last_login_is_taken_once() {
        let state = AppState::default();
        state.set_last_login(LoginOutcome::Error("x".into()));
        assert!(state.take_last_login().is_some());
        assert!(state.take_last_login().is_none());
    }

    #[test]
    fn logged_in_reflects_client_presence() {
        let state = AppState::default();
        assert!(!state.is_logged_in());
        state.logout();
        assert!(!state.is_logged_in());
    }

    #[test]
    fn fail_tidal_signals_only_unauthorized() {
        let state = AppState::default();
        assert_eq!(state.fail_tidal(Error::Unauthorized), "unauthorized");
        assert!(state.session_expired());

        let other = AppState::default();
        assert_eq!(other.fail_tidal(Error::RateLimited), "rate limited");
        assert!(!other.session_expired());
    }

    #[test]
    fn notify_session_expired_is_idempotent_without_a_handle() {
        let state = AppState::default();
        state.notify_session_expired();
        state.notify_session_expired();
        assert!(state.session_expired());
    }

    #[test]
    fn logout_clears_the_expired_flag() {
        let state = AppState::default();
        state.notify_session_expired();
        state.logout();
        assert!(!state.session_expired());
    }

    #[test]
    fn scrobbler_starts_unset_and_is_set_once() {
        let state = AppState::default();
        assert!(state.scrobbler().is_none());
        let service = crate::scrobble::ScrobblerService::new(
            reqwest::Client::new(),
            "http://127.0.0.1:1",
            "http://127.0.0.1:1",
            std::sync::Arc::new(crate::scrobble::credentials::MemoryCredentialStore::default()),
            String::new(),
            String::new(),
            false,
            false,
        );
        state.set_scrobbler(service);
        assert!(state.scrobbler().is_some());
    }

    #[test]
    fn session_saver_starts_unset_and_is_set_once() {
        let state = AppState::default();
        assert!(state.session_saver().is_none());
        let dir = std::env::temp_dir().join(format!("oxitide-state-saver-{}", std::process::id()));
        let saver = Arc::new(crate::session::SessionSaver::start(
            dir.join("session.json"),
            std::time::Duration::from_secs(60),
        ));
        state.set_session_saver(saver);
        assert!(state.session_saver().is_some());
    }

    #[test]
    fn history_starts_unset_and_is_set_once() {
        let state = AppState::default();
        assert!(state.history().is_none());
        let dir =
            std::env::temp_dir().join(format!("oxitide-state-history-{}", std::process::id()));
        let store = Arc::new(crate::history::HistoryStore::start(
            dir.join("history.jsonl"),
            100,
            true,
        ));
        state.set_history(store);
        assert!(state.history().is_some());
    }

    #[test]
    fn track_flags_starts_unset_and_is_set_once() {
        let state = AppState::default();
        assert!(state.track_flags().is_none());
        let store = Arc::new(crate::track_flags::TrackFlagsStore::start(None));
        state.set_track_flags(store);
        assert!(state.track_flags().is_some());
    }

    #[test]
    fn pre_mini_stash_is_set_and_taken_once() {
        let state = AppState::default();
        assert_eq!(state.pre_mini(), None);
        let geometry = crate::window::FullGeometry {
            width: 1200,
            height: 800,
            x: Some(1),
            y: Some(2),
            maximized: false,
        };
        state.set_pre_mini(geometry);
        assert_eq!(state.pre_mini(), Some(geometry));
        assert_eq!(state.take_pre_mini(), Some(geometry));
        assert_eq!(state.pre_mini(), None);
    }

    #[test]
    fn keyring_status_round_trips() {
        let state = AppState::default();
        assert!(state.keyring_status().persistent);
        state.set_keyring_status(KeyringStatus::unavailable("no secret service"));
        let status = state.keyring_status();
        assert!(!status.persistent);
        assert_eq!(status.reason.as_deref(), Some("no secret service"));
    }

    #[test]
    fn selected_token_store_is_returned_by_later_reads() {
        use oxitide_tidal::token_store::{MemoryStore, TokenSet};
        let state = AppState::default();
        assert!(state.token_store().is_none());
        let store: Arc<dyn TokenStore> = Arc::new(MemoryStore::default());
        let tokens = TokenSet {
            access_token: "a".into(),
            refresh_token: None,
            token_type: "Bearer".into(),
            expires_at: None,
        };
        store.save(&tokens).unwrap();
        state.set_token_store(store);
        let loaded = state.token_store().unwrap().load().unwrap().unwrap();
        assert_eq!(loaded.access_token, "a");
    }

    fn dead_client() -> TidalClient {
        use oxitide_tidal::auth::SessionInfo;
        use oxitide_tidal::token_store::{MemoryStore, TokenSet};
        TidalClient::new(
            reqwest::Client::new(),
            "http://127.0.0.1:9",
            "http://127.0.0.1:9/token",
            SessionInfo {
                session_id: "s".into(),
                country_code: "GR".into(),
                user_id: 1,
            },
            TokenSet {
                access_token: "AT".into(),
                refresh_token: None,
                token_type: "Bearer".into(),
                expires_at: None,
            },
            Arc::new(MemoryStore::default()),
        )
    }

    #[test]
    fn the_default_state_has_tidal_enabled_and_default() {
        let state = AppState::default();
        assert!(state.sources.is_enabled("tidal"));
        assert_eq!(
            state
                .sources
                .default_key()
                .map(|key| key.as_str().to_string()),
            Some("tidal".into())
        );
    }

    #[test]
    fn a_config_write_applies_the_sources_section() {
        let state = AppState::default();
        let mut config = state.config();
        config.sources.disabled = vec!["tidal".into()];
        state.set_config(config);
        assert!(!state.sources.is_enabled("tidal"));
        assert_eq!(
            state.sources.infos()[0].state,
            oxitide_core::SourceState::Disabled
        );
    }

    #[test]
    fn source_events_without_a_handle_are_dropped() {
        let state = AppState::default();
        let info = state.sources.infos().pop().unwrap();
        state.sources_changed([info]);
    }

    #[tokio::test]
    async fn signing_in_and_out_reaches_the_tidal_source() {
        let state = AppState::default();
        state.set_client(dead_client()).unwrap();
        assert!(state.is_logged_in());
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::Ready
        );
        state.logout();
        assert!(!state.is_logged_in());
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::SignedOut
        );
    }

    /// The player outlives a sign-out, so nothing else would end the check.
    #[tokio::test]
    async fn signing_out_stops_the_queue_check() {
        let state = AppState::default();
        let (running, stopped) = tokio::sync::oneshot::channel::<()>();
        state.set_filter_sweep(Some(tauri::async_runtime::spawn(async move {
            let _running = running;
            std::future::pending::<()>().await;
        })));
        state.logout();
        let ended = tokio::time::timeout(Duration::from_secs(10), stopped).await;
        assert!(
            ended.is_ok(),
            "the check went on after its login was signed out"
        );
    }

    #[tokio::test]
    async fn an_expired_session_reaches_the_tidal_source() {
        let state = AppState::default();
        state.set_client(dead_client()).unwrap();
        state.notify_session_expired();
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::SignedOut
        );
        state.clear_session_expired();
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::Ready,
            "a new login clears the expiry the old player reported"
        );
    }

    #[tokio::test]
    async fn a_tidal_auth_failure_on_a_generic_command_expires_the_session() {
        use oxitide_core::SourceError;

        let state = AppState::default();
        state.set_client(dead_client()).unwrap();
        let text = state.source_failed(
            "tidal",
            SourceError::Auth("tidal error: unauthorized".into()),
        );
        assert_eq!(text, "tidal error: unauthorized");
        assert!(state.session_expired());
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::SignedOut
        );
    }

    #[tokio::test]
    async fn other_source_failures_leave_the_session_alone() {
        use oxitide_core::SourceError;

        let state = AppState::default();
        state.set_client(dead_client()).unwrap();
        state.source_failed("tidal", SourceError::Network("down".into()));
        state.source_failed("local", SourceError::Auth("not tidal".into()));
        assert!(!state.session_expired(), "only TIDAL's Auth expires TIDAL");

        let signed_out = AppState::default();
        signed_out.source_failed("tidal", SourceError::Auth("TIDAL is signed out".into()));
        assert!(
            !signed_out.session_expired(),
            "a signed-out TIDAL has no session to expire"
        );
    }

    /// A player whose engine plays nothing: the resolver refuses every track and
    /// the output is silent.
    fn silent_player(dir: &std::path::Path) -> Player {
        struct Silent;
        impl oxitide_core::Playback for Silent {
            fn resolve(
                &self,
                track: &oxitide_core::TrackRef,
                _quality: oxitide_core::Quality,
            ) -> Result<oxitide_core::Resolved, oxitide_core::SourceError> {
                Err(oxitide_core::SourceError::Unavailable(format!(
                    "silent: {track}"
                )))
            }
        }
        let engine = Engine::new(
            Arc::new(Silent),
            || Arc::new(oxitide_audio::fetch::HttpFetcher::default()),
            Box::new(oxitide_audio::output::NullOutput::new()),
            oxitide_core::Quality::High,
            oxitide_audio::cache::DiskCache::new(dir.join("cache"), 1 << 20),
            true,
        );
        Player { engine }
    }

    #[tokio::test]
    async fn the_player_outlives_sign_in_sign_out_and_expiry() {
        let dir = std::env::temp_dir().join(format!("oxitide-state-player-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::default();
        state.set_player(silent_player(&dir));
        let built = state.player().expect("the player is in the slot");

        state.set_client(dead_client()).unwrap();
        state.clear_session_expired();
        state.notify_session_expired();
        state.logout();
        state.set_client(dead_client()).unwrap();
        state.logout();

        let kept = state
            .player()
            .expect("sign-in and sign-out keep the player");
        assert!(Arc::ptr_eq(&built, &kept), "the engine was replaced");
        built.engine.shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_waiter_is_released_when_the_startup_build_finishes() {
        let state = Arc::new(AppState::default());
        let waiter = {
            let state = Arc::clone(&state);
            tokio::spawn(async move { state.wait_for_player().await })
        };
        tokio::task::yield_now().await;
        state.finish_player_build(Ok(()));
        assert_eq!(waiter.await.unwrap(), Ok(()));

        let failed = AppState::default();
        failed.finish_player_build(Err("no audio output".into()));
        assert_eq!(
            failed.wait_for_player().await,
            Err("no audio output".to_string())
        );
    }

    #[tokio::test]
    async fn a_tidal_ref_fails_as_signed_out_while_a_local_ref_still_resolves() {
        use oxitide_core::{Playback, Quality, SourceError, TrackRef};
        use oxitide_local::index::{Index, OpenStatus};
        use oxitide_local::volume::VolumeLookup;

        use crate::sources::local::testing::{temp_dir, FakeLookup};
        use crate::sources::local::LocalLibrary;

        let dir = temp_dir("state-router");
        let lookup = FakeLookup::with(Vec::new());
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let catalog = oxitide_local::catalog::LocalCatalog::new(
            index,
            lookup.clone() as Arc<dyn VolumeLookup + Send + Sync>,
            Vec::new(),
        )
        .unwrap();
        let state = AppState::default();
        state
            .sources
            .local()
            .unwrap()
            .attach(LocalLibrary { catalog }, OpenStatus::Ready);
        let router = crate::sources::Router::new(Arc::clone(&state.sources));

        state.set_client(dead_client()).unwrap();
        state.logout();

        let tidal = router
            .resolve(&TrackRef::tidal(1), Quality::High)
            .unwrap_err();
        // Unavailable, not Auth: the engine skips it and a mixed queue plays on.
        assert!(
            matches!(&tidal, SourceError::Unavailable(message) if message.contains("signed out")),
            "{tidal:?}"
        );
        let local = router
            .resolve(&TrackRef::parse("local:f3k9a").unwrap(), Quality::High)
            .unwrap_err();
        assert!(
            !matches!(local, SourceError::Auth(_)),
            "the Local source answers: {local:?}"
        );
        assert!(
            local.to_string().contains("not in the local library"),
            "{local}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_engine_auth_error_expires_only_a_live_session() {
        let state = AppState::default();
        state.engine_auth_failed();
        assert!(
            !state.session_expired(),
            "a signed-out TIDAL has no session to expire"
        );

        state.set_client(dead_client()).unwrap();
        state.engine_auth_failed();
        assert!(state.session_expired(), "a live session expires");
        assert_eq!(
            state.sources.info("tidal").unwrap().state,
            oxitide_core::SourceState::SignedOut
        );

        state.clear_session_expired();
        state.logout();
        state.engine_auth_failed();
        assert!(
            !state.session_expired(),
            "a sign-out does not read as an expiry"
        );
    }

    fn info(key: &str, state: SourceState) -> SourceInfo {
        SourceInfo {
            key: oxitide_core::SourceKey::new(key).unwrap(),
            kind: if key == crate::sources::TIDAL_KEY {
                oxitide_core::SourceKind::Tidal
            } else {
                oxitide_core::SourceKind::Local
            },
            name: key.into(),
            state,
            message: None,
            activity: oxitide_core::SourceActivity::None,
            caps: oxitide_core::Capabilities::none(),
        }
    }

    #[test]
    fn the_start_gate_follows_the_sources_and_the_onboarding_marker() {
        use SourceState::{Disabled, NeedsSetup, Offline, Ready, SignedOut};

        let table = [
            // A fresh install (not onboarded): TIDAL never signed in, Local without folders.
            (
                vec![info("tidal", SignedOut), info("local", NeedsSetup)],
                false,
                AppGate::Onboarding,
            ),
            // Quit mid-onboarding after TIDAL signed in: the app opens, Local is set up later.
            (
                vec![info("tidal", Ready), info("local", NeedsSetup)],
                false,
                AppGate::App,
            ),
            (
                vec![info("tidal", SignedOut), info("local", Ready)],
                false,
                AppGate::App,
            ),
            // Quit mid-onboarding before any source was set up: onboarding again.
            (
                vec![info("tidal", SignedOut), info("local", Disabled)],
                false,
                AppGate::Onboarding,
            ),
            // Nothing enabled, onboarded or not.
            (
                vec![info("tidal", Disabled), info("local", Disabled)],
                true,
                AppGate::Onboarding,
            ),
            (
                vec![info("tidal", Disabled), info("local", Disabled)],
                false,
                AppGate::Onboarding,
            ),
            // Onboarding finished, and TIDAL the only enabled source and signed out.
            (
                vec![info("tidal", SignedOut), info("local", Disabled)],
                true,
                AppGate::TidalLogin,
            ),
            // Onboarding finished: another source enabled, so the app runs and TIDAL
            // shows its own sign-in.
            (
                vec![info("tidal", SignedOut), info("local", NeedsSetup)],
                true,
                AppGate::App,
            ),
            (
                vec![info("tidal", SignedOut), info("local", Ready)],
                true,
                AppGate::App,
            ),
            (
                vec![info("tidal", Disabled), info("local", NeedsSetup)],
                true,
                AppGate::App,
            ),
            (
                vec![info("tidal", Disabled), info("local", Ready)],
                true,
                AppGate::App,
            ),
            // Signed in, or offline with cached tracks: never the login.
            (
                vec![info("tidal", Ready), info("local", Disabled)],
                true,
                AppGate::App,
            ),
            (
                vec![info("tidal", Offline), info("local", Disabled)],
                true,
                AppGate::App,
            ),
        ];
        for (infos, onboarded, expected) in table {
            assert_eq!(
                gate_for(&infos, onboarded),
                expected,
                "{infos:?}, onboarded: {onboarded}"
            );
        }
    }

    #[test]
    fn tidal_is_the_only_enabled_source_only_when_nothing_else_is_enabled() {
        use SourceState::{Disabled, NeedsSetup, Ready, SignedOut};

        assert!(only_tidal_enabled(&[
            info("tidal", SignedOut),
            info("local", Disabled),
        ]));
        assert!(only_tidal_enabled(&[info("tidal", Ready)]));
        assert!(!only_tidal_enabled(&[
            info("tidal", SignedOut),
            info("local", NeedsSetup),
        ]));
        assert!(!only_tidal_enabled(&[info("local", Ready)]));
        assert!(!only_tidal_enabled(&[
            info("tidal", Disabled),
            info("local", Disabled),
        ]));
    }

    #[test]
    fn the_expiry_payload_follows_the_enabled_sources() {
        let state = AppState::default();
        assert_eq!(
            state.session_expired_payload(),
            SessionExpired { tidal_only: false },
            "Local is enabled too"
        );
        let mut config = state.config();
        config.sources.disabled = vec!["local".into()];
        state.set_config(config);
        assert_eq!(
            state.session_expired_payload(),
            SessionExpired { tidal_only: true }
        );
    }

    #[test]
    fn the_engine_is_released_at_exit_and_only_there() {
        let dir = std::env::temp_dir().join(format!("oxitide-state-exit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::default();
        state.set_player(silent_player(&dir));
        assert!(state.player().is_some());
        state.shut_down_player();
        assert!(state.player().is_none());
        state.shut_down_player();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exit_does_not_wait_for_a_subscriber_that_holds_the_engine() {
        let dir = std::env::temp_dir().join(format!("oxitide-state-stall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::default();
        state.set_player(silent_player(&dir));
        let player = state.player().expect("the player is in the slot");

        // A subscriber that stalls inside its first event holds the engine's
        // listeners lock, as a tray tooltip update does while it waits for the main
        // thread. Exit must not wait behind it.
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(release_rx);
        let first = AtomicBool::new(true);
        player.engine.subscribe(Arc::new(move |_event| {
            if first.swap(false, Ordering::SeqCst) {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().unwrap().recv();
            }
        }));
        let emitting = {
            let player = Arc::clone(&player);
            std::thread::spawn(move || {
                let _ = player
                    .engine
                    .handle(oxitide_audio::engine::EngineCmd::Clear);
            })
        };
        entered_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the subscriber was entered");

        let started = std::time::Instant::now();
        state.shut_down_player();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "exit waited behind the subscriber"
        );
        assert!(state.player().is_none());

        release_tx.send(()).unwrap();
        emitting.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fresh_start_opens_onboarding_and_a_tidal_only_signed_out_start_the_login() {
        let state = AppState::default();
        assert_eq!(state.app_gate(), AppGate::Onboarding, "not onboarded yet");

        let mut config = state.config();
        config.ui.onboarded = true;
        state.set_config(config);
        assert_eq!(
            state.app_gate(),
            AppGate::App,
            "TIDAL and Local are both enabled, so the app runs"
        );

        let mut config = state.config();
        config.sources.disabled = vec!["local".into()];
        state.set_config(config);
        assert_eq!(state.app_gate(), AppGate::TidalLogin);
    }

    #[test]
    fn the_library_is_taken_out_for_a_restore_and_a_failure_stays() {
        let state = AppState::default();
        assert_eq!(
            state.take_library().unwrap_err(),
            "the library is still opening"
        );
        state.set_library(LibraryStatus::Failed("no disk".into()));
        assert!(state.take_library().unwrap().is_none());
        assert_eq!(state.library().unwrap_err(), "no disk", "a failure stays");
        assert!(!state.restoring());
        state.set_restoring(true);
        assert!(state.restoring());
        assert!(!state.library_notice_dismissed());
        state.dismiss_library_notice();
        assert!(state.library_notice_dismissed());
    }
}
