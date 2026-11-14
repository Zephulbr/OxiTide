use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use oxitide_audio::cache::DiskCache;
use oxitide_audio::engine::Engine;
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::pkce::Pkce;
use oxitide_tidal::shares::PlaylistInvite;
use oxitide_tidal::token_store::{KeyringStatus, TokenStore};
use oxitide_tidal::Error;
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
    /// System tray handle; `None` when the tray could not be created.
    pub tray: Mutex<Option<tauri::tray::TrayIcon>>,
    /// The tray menu's items, relabelled when the shell language changes.
    pub tray_items: Mutex<crate::tray::TrayItems>,
    /// The process-wide token store chosen at startup (keyring or session-only).
    pub token_store: RwLock<Option<Arc<dyn TokenStore>>>,
    /// Result of the startup keyring probe, exposed to the UI.
    pub keyring_status: Mutex<Option<KeyringStatus>>,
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
    /// The release `check_for_update` found, kept for `install_update`.
    pub pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
    /// Album release dates for track sorting, opened on first use.
    album_dates: std::sync::OnceLock<Arc<crate::album_dates::AlbumDatesStore>>,
    /// Collaborator invitations made this session (cleared on sign-out).
    pub invites: InviteCache,
    /// Keeps the queue going with similar tracks (`[playback] autoplay`).
    pub autoplay: crate::autoplay::Autoplay,
    /// What each output device can play (the picker's "Up to …" line).
    pub device_caps: crate::device_caps::DeviceCapsStore,
    /// The devices the picker last listed, for remembering a selected or
    /// pinned device's name while it is unplugged.
    pub last_devices: Mutex<Vec<oxitide_audio::output::OutputDevice>>,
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

    /// A fresh TIDAL client: remember it and tell the source, which builds the
    /// engine's resolver here. A resolver failure is a login failure, as when
    /// `build_player` used to build it.
    pub fn set_client(&self, client: TidalClient) -> Result<(), String> {
        let changed = self.sources.tidal_signed_in(client.clone())?;
        *self.client.write().unwrap() = Some(client);
        if let Some(info) = changed {
            self.sources_changed([info]);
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

    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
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

    pub fn set_media(&self, session: crate::media_controls::MediaSession) {
        *self.media.lock().unwrap() = Some(session);
    }

    pub fn take_media(&self) -> Option<crate::media_controls::MediaSession> {
        self.media.lock().unwrap().take()
    }

    pub fn set_discord(&self, service: crate::discord::DiscordPresence) {
        *self.discord.lock().unwrap() = Some(service);
    }

    pub fn take_discord(&self) -> Option<crate::discord::DiscordPresence> {
        self.discord.lock().unwrap().take()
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

    /// Flag the session as expired and tell the UI to show the login screen.
    /// Idempotent: the first signal wins. TIDAL's source hears about it every
    /// time (the source itself deduplicates its reported state).
    pub fn notify_session_expired(&self) {
        let changed = self.sources.tidal_session_expired();
        if !self.session_expired.swap(true, Ordering::SeqCst) {
            tracing::warn!("TIDAL session expired; waiting for a new login");
            if let Some(handle) = self.handle.lock().unwrap().as_ref() {
                let _ = handle.emit("session_expired", ());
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

    pub fn logout(&self) {
        let _ = self.take_media();
        let _ = self.take_discord();
        *self.client.write().unwrap() = None;
        let changed = self.sources.tidal_signed_out();
        let old = self.player.write().unwrap().take();
        drop(old); // outside the lock, as in `set_player`
        self.invites.clear();
        self.clear_session_expired();
        if let Some(info) = changed {
            self.sources_changed([info]);
        }
    }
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
}
